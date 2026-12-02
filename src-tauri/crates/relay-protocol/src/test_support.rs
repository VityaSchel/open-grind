use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::future::{ready, Future};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::pin::{pin, Pin};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use crate::credential::Credential;
pub(crate) use crate::fixtures::{
	private_key, raw_signature, reference_key, REFERENCE_PUBLIC,
	REFERENCE_SCALAR,
};
use crate::hex;
use crate::lane::GrindrLane;
use crate::ledger::{
	Edit, Ledger, RelayCommitment, RelayRecord, Store, Unwritten,
};
use crate::registrar::{Registrar, RelayAnswer, Settling, TokenRegistry};
use crate::relay_key::RelayKey;
use crate::stop::{
	KillSwitch, PendingStop, Shutdown, Stop, StopGate, StopRetry,
};

pub(crate) const SMALL_PUBLIC: &str = concat!(
	"04",
	"dc7cecff045d94a8b74b34e397899baef9c22554d69132621005aeb8ba473a30",
	"6396e07f1b9f5eb7bc1aa09437b9abf61646722972a80b187d56e600e96f1248",
);

pub(crate) const PUSH_JSON: &str =
	r#"{"type":"push","ts":1793000000,"data":{"body":"hey"}}"#;

pub(crate) fn resync_json() -> String {
	format!(
		r#"{{"type":"resync","ts":1793000000,"fcmToken":"fid:APA91bX","relayKey":"{REFERENCE_PUBLIC}"}}"#
	)
}

pub(crate) fn small_key() -> RelayKey {
	RelayKey::from_hex(SMALL_PUBLIC).expect("small key")
}

pub(crate) fn bytes(hex: &str) -> Vec<u8> {
	hex::decode(hex).expect("hex fixture")
}

pub(crate) fn ready_now<F: Future>(future: F) -> F::Output {
	let mut future = pin!(future);
	match future
		.as_mut()
		.poll(&mut Context::from_waker(Waker::noop()))
	{
		Poll::Ready(output) => output,
		Poll::Pending => panic!("the future waited on something"),
	}
}

pub(crate) fn poll_once<F: Future + ?Sized>(
	future: Pin<&mut F>,
) -> Poll<F::Output> {
	future.poll(&mut Context::from_waker(Waker::noop()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stored {
	String(String),
	Long(i64),
	Strings(BTreeSet<String>),
}

pub(crate) fn text(value: &str) -> Stored {
	Stored::String(value.to_owned())
}

pub(crate) fn set(values: &[&str]) -> BTreeSet<String> {
	values.iter().map(|value| (*value).to_owned()).collect()
}

#[derive(Default)]
pub(crate) struct MemoryStore {
	pub(crate) values: RefCell<BTreeMap<String, Stored>>,
	pub(crate) writes: Cell<usize>,
	pub(crate) refused: RefCell<BTreeSet<String>>,
	pub(crate) refused_once: RefCell<BTreeSet<String>>,
	pub(crate) ignored: RefCell<BTreeSet<String>>,
}

impl MemoryStore {
	pub(crate) fn refuse(&self, key: &str) {
		self.refused.borrow_mut().insert(key.to_owned());
	}

	pub(crate) fn refuse_once(&self, key: &str) {
		self.refused_once.borrow_mut().insert(key.to_owned());
	}

	pub(crate) fn ignore(&self, key: &str) {
		self.ignored.borrow_mut().insert(key.to_owned());
	}
}

impl From<Unwritten> for String {
	fn from(_: Unwritten) -> String {
		"unwritten".to_owned()
	}
}

impl From<Unwritten> for () {
	fn from(_: Unwritten) {}
}

impl Store for MemoryStore {
	fn keys(&self) -> BTreeSet<String> {
		self.values.borrow().keys().cloned().collect()
	}

	fn string(&self, key: &str) -> Option<String> {
		match self.values.borrow().get(key) {
			Some(Stored::String(value)) => Some(value.clone()),
			_ => None,
		}
	}

	fn long(&self, key: &str) -> Option<i64> {
		match self.values.borrow().get(key) {
			Some(Stored::Long(value)) => Some(*value),
			_ => None,
		}
	}

	fn strings(&self, key: &str) -> BTreeSet<String> {
		match self.values.borrow().get(key) {
			Some(Stored::Strings(values)) => values.clone(),
			_ => BTreeSet::new(),
		}
	}

	fn contains(&self, key: &str) -> bool {
		self.values.borrow().contains_key(key)
	}

	fn edit(&self, edits: Vec<Edit>) -> Result<(), Unwritten> {
		if edits
			.iter()
			.any(|edit| self.refused.borrow().contains(edit.key()))
		{
			return Err(Unwritten);
		}
		let refused_once: Vec<String> = edits
			.iter()
			.map(|edit| edit.key().to_owned())
			.filter(|key| self.refused_once.borrow().contains(key))
			.collect();
		if !refused_once.is_empty() {
			let mut once = self.refused_once.borrow_mut();
			for key in &refused_once {
				once.remove(key);
			}
			return Err(Unwritten);
		}
		let mut values = self.values.borrow_mut();
		for edit in edits
			.into_iter()
			.filter(|edit| !self.ignored.borrow().contains(edit.key()))
		{
			match edit {
				Edit::PutString { key, value } => {
					values.insert(key, Stored::String(value));
				}
				Edit::PutLong { key, value } => {
					values.insert(key, Stored::Long(value));
				}
				Edit::PutStrings {
					key,
					values: strings,
				} => {
					values.insert(key, Stored::Strings(strings));
				}
				Edit::Remove { key } => {
					values.remove(&key);
				}
			}
		}
		self.writes.set(self.writes.get() + 1);
		Ok(())
	}

	fn sealing_failed(&self) -> bool {
		self.refused.borrow().contains("orphaned_records")
	}
}

pub(crate) const NOW: i64 = 1_793_000_000;
pub(crate) const DAY: i64 = 86_400;
pub(crate) const PROFILE: &str = "1001";
pub(crate) const OTHER_PROFILE: &str = "2002";
pub(crate) const DEVICE_TOKEN: &str = concat!(
	"5f2c9a0e4b7d1c3e8a6f0b2d4c6e8a0f",
	"1b3d5f7a9c2e4a6c8e0b2d4f6a8c0e1d",
);
pub(crate) const P256DH: &str = concat!(
	"BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-",
	"AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
);
pub(crate) const OTHER_P256DH: &str = concat!(
	"BNx87P8EXZSot0s045eJm675wiVU1pEyYhAFrri6RzowY5bgfxufXre8GqCUN7mr9hZGc",
	"ilyqAsYfVbmAOlvEkg",
);
pub(crate) const AUTH_SECRET: &str = "BTBZMqHH6r4Tts7J_aSIgg";

pub(crate) fn record() -> RelayRecord {
	RelayRecord {
		p256dh: P256DH.to_owned(),
		credential: Credential::Auth(AUTH_SECRET.to_owned()),
	}
}

pub(crate) fn other_record() -> RelayRecord {
	RelayRecord {
		p256dh: OTHER_P256DH.to_owned(),
		credential: Credential::Auth(AUTH_SECRET.to_owned()),
	}
}

type Answer = Box<dyn Fn(&str) -> RelayAnswer>;

pub(crate) struct FakeGrindr {
	pub(crate) register_answer: RefCell<Answer>,
	pub(crate) unregister_answer: RefCell<Answer>,
	pub(crate) calls: RefCell<Vec<String>>,
	pub(crate) limits: RefCell<Vec<i64>>,
}

impl FakeGrindr {
	fn new() -> FakeGrindr {
		FakeGrindr {
			register_answer: RefCell::new(Box::new(|_| RelayAnswer::Accepted)),
			unregister_answer: RefCell::new(Box::new(|_| {
				RelayAnswer::Accepted
			})),
			calls: RefCell::new(Vec::new()),
			limits: RefCell::new(Vec::new()),
		}
	}

	pub(crate) fn answer_registers(
		&self,
		answer: impl Fn(&str) -> RelayAnswer + 'static,
	) {
		*self.register_answer.borrow_mut() = Box::new(answer);
	}

	pub(crate) fn answer_unregisters(
		&self,
		answer: impl Fn(&str) -> RelayAnswer + 'static,
	) {
		*self.unregister_answer.borrow_mut() = Box::new(answer);
	}

	pub(crate) fn calls(&self) -> Vec<String> {
		self.calls.borrow().clone()
	}

	pub(crate) fn clear(&self) {
		self.calls.borrow_mut().clear();
	}
}

impl TokenRegistry for FakeGrindr {
	fn register(
		&self,
		token: &str,
		profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send {
		self.calls
			.borrow_mut()
			.push(format!("register {token} {profile_id}"));
		ready((self.register_answer.borrow())(token))
	}

	fn unregister(
		&self,
		token: &str,
		profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send {
		self.calls
			.borrow_mut()
			.push(format!("unregister {token} {profile_id}"));
		ready((self.unregister_answer.borrow())(token))
	}

	fn unregister_within(
		&self,
		token: &str,
		profile_id: &str,
		limit_ms: i64,
	) -> impl Future<Output = Option<RelayAnswer>> + Send {
		self.limits.borrow_mut().push(limit_ms);
		self.calls
			.borrow_mut()
			.push(format!("unregister {token} {profile_id}"));
		ready(Some((self.unregister_answer.borrow())(token)))
	}
}

pub(crate) struct Settled;

impl Settling for Settled {
	fn settled(&self) -> bool {
		true
	}
}

pub(crate) struct PairingBench {
	pub(crate) ledger: Ledger<MemoryStore>,
	pub(crate) grindr: FakeGrindr,
	pub(crate) lane: GrindrLane,
	pub(crate) clock: Arc<AtomicI64>,
	pub(crate) dropped: Arc<Mutex<Vec<usize>>>,
}

pub(crate) struct Pairing<'a> {
	pub(crate) instance: &'a str,
	pub(crate) key: &'a str,
	pub(crate) token: &'a str,
	pub(crate) profile_id: &'a str,
	pub(crate) ts: i64,
}

impl Default for Pairing<'_> {
	fn default() -> Self {
		Pairing {
			instance: "relay-a",
			key: REFERENCE_PUBLIC,
			token: "id:t1",
			profile_id: PROFILE,
			ts: NOW,
		}
	}
}

impl PairingBench {
	pub(crate) fn new() -> PairingBench {
		let clock = Arc::new(AtomicI64::new(NOW));
		let dropped = Arc::new(Mutex::new(Vec::new()));
		let ledger_clock = Arc::clone(&clock);
		let ledger_dropped = Arc::clone(&dropped);
		PairingBench {
			ledger: Ledger::new(MemoryStore::default(), move || {
				ledger_clock.load(Ordering::SeqCst)
			})
			.on_tokens_dropped(move |count| {
				ledger_dropped.lock().unwrap().push(count);
			}),
			grindr: FakeGrindr::new(),
			lane: GrindrLane::new(),
			clock,
			dropped,
		}
	}

	pub(crate) fn advance(&self, seconds: i64) {
		self.clock.fetch_add(seconds, Ordering::SeqCst);
	}

	pub(crate) fn dropped(&self) -> Vec<usize> {
		self.dropped.lock().unwrap().clone()
	}

	pub(crate) fn store(&self) -> &MemoryStore {
		self.ledger.store()
	}

	pub(crate) fn values(&self) -> BTreeMap<String, Stored> {
		self.store().values.borrow().clone()
	}

	pub(crate) fn keys(&self) -> BTreeSet<String> {
		self.store().keys()
	}

	pub(crate) fn writes(&self) -> usize {
		self.store().writes.get()
	}

	pub(crate) fn registrar(
		&self,
	) -> Registrar<'_, MemoryStore, FakeGrindr, Settled> {
		Registrar::in_lane(&self.ledger, &self.grindr, &Settled, &self.lane)
	}

	pub(crate) fn pair(&self, pairing: Pairing<'_>) -> Option<String> {
		self.commit(pairing, Some(pairing.token))
	}

	pub(crate) fn pair_waiting(&self, pairing: Pairing<'_>) -> Option<String> {
		self.commit(pairing, None)
	}

	fn commit(
		&self,
		pairing: Pairing<'_>,
		token: Option<&str>,
	) -> Option<String> {
		self.ledger
			.commit(&RelayCommitment {
				instance: pairing.instance.to_owned(),
				relay_key_hex: pairing.key.to_owned(),
				profile_id: pairing.profile_id.to_owned(),
				fcm_token: token.map(str::to_owned),
				to: Some(DEVICE_TOKEN.to_owned()),
				p256dh: P256DH.to_owned(),
				credential: Credential::Auth(AUTH_SECRET.to_owned()),
				resync_ts: pairing.ts,
			})
			.unwrap()
	}

	pub(crate) fn pair_instance(&self, instance: &str) -> Option<String> {
		self.pair(Pairing {
			instance,
			..Pairing::default()
		})
	}

	pub(crate) fn pair_token(&self, instance: &str, token: &str) {
		self.pair(Pairing {
			instance,
			token,
			..Pairing::default()
		});
	}
}

impl Clone for Pairing<'_> {
	fn clone(&self) -> Self {
		*self
	}
}

impl Copy for Pairing<'_> {}

pub(crate) struct Killed;

pub(crate) struct Steps {
	taken: Cell<usize>,
	kill_before: Option<usize>,
}

impl Steps {
	pub(crate) fn new(kill_before: Option<usize>) -> Steps {
		Steps {
			taken: Cell::new(0),
			kill_before,
		}
	}

	pub(crate) fn step(&self) {
		self.taken.set(self.taken.get() + 1);
		if Some(self.taken.get()) == self.kill_before {
			std::panic::panic_any(Killed);
		}
	}

	pub(crate) fn taken(&self) -> usize {
		self.taken.get()
	}
}

pub(crate) fn survives(run: impl FnOnce()) -> bool {
	catch_unwind(AssertUnwindSafe(run)).is_ok()
}

pub(crate) struct Killable<'a> {
	pub(crate) store: &'a MemoryStore,
	pub(crate) steps: &'a Steps,
}

impl Store for Killable<'_> {
	fn keys(&self) -> BTreeSet<String> {
		self.store.keys()
	}

	fn string(&self, key: &str) -> Option<String> {
		self.store.string(key)
	}

	fn long(&self, key: &str) -> Option<i64> {
		self.store.long(key)
	}

	fn strings(&self, key: &str) -> BTreeSet<String> {
		self.store.strings(key)
	}

	fn contains(&self, key: &str) -> bool {
		self.store.contains(key)
	}

	fn edit(&self, edits: Vec<Edit>) -> Result<(), Unwritten> {
		self.steps.step();
		self.store.edit(edits)
	}
}

pub(crate) struct LiveGrindr {
	pub(crate) live: RefCell<BTreeMap<String, String>>,
	pub(crate) calls: RefCell<Vec<String>>,
	pub(crate) signed_in_as: RefCell<Option<String>>,
}

impl LiveGrindr {
	fn new() -> LiveGrindr {
		LiveGrindr {
			live: RefCell::new(BTreeMap::new()),
			calls: RefCell::new(Vec::new()),
			signed_in_as: RefCell::new(Some(PROFILE.to_owned())),
		}
	}

	pub(crate) fn live_tokens(&self) -> BTreeSet<String> {
		self.live.borrow().keys().cloned().collect()
	}

	pub(crate) fn registered_any(&self) -> bool {
		self.calls
			.borrow()
			.iter()
			.any(|call| call.starts_with("register"))
	}

	fn answer(&self, profile_id: &str) -> Option<RelayAnswer> {
		(self.signed_in_as.borrow().as_deref() != Some(profile_id))
			.then_some(RelayAnswer::AccountChanged)
	}
}

pub(crate) struct Device {
	pub(crate) store: MemoryStore,
	pub(crate) grindr: LiveGrindr,
	pub(crate) server: RefCell<Vec<String>>,
	pub(crate) effects: RefCell<Vec<String>>,
	pub(crate) clock: Arc<AtomicI64>,
}

pub(crate) const OLD: &str = "id:old";

impl Device {
	pub(crate) fn new() -> Device {
		let device = Device::unpaired();
		let ledger = Ledger::new(&device.store, || NOW);
		ledger
			.commit(&RelayCommitment {
				instance: "relay-a".to_owned(),
				relay_key_hex: REFERENCE_PUBLIC.to_owned(),
				profile_id: PROFILE.to_owned(),
				fcm_token: Some(OLD.to_owned()),
				to: Some(DEVICE_TOKEN.to_owned()),
				p256dh: P256DH.to_owned(),
				credential: Credential::Auth(AUTH_SECRET.to_owned()),
				resync_ts: NOW,
			})
			.unwrap();
		ledger.record_registered(OLD).unwrap();
		device
			.grindr
			.live
			.borrow_mut()
			.insert(OLD.to_owned(), PROFILE.to_owned());
		device
	}

	pub(crate) fn unpaired() -> Device {
		Device {
			store: MemoryStore::default(),
			grindr: LiveGrindr::new(),
			server: RefCell::new(Vec::new()),
			effects: RefCell::new(Vec::new()),
			clock: Arc::new(AtomicI64::new(NOW)),
		}
	}

	pub(crate) fn advance(&self, seconds: i64) {
		self.clock.fetch_add(seconds, Ordering::SeqCst);
	}

	pub(crate) fn refuse(&self, key: &str) {
		self.store.refuse(key);
	}

	pub(crate) fn ignore(&self, key: &str) {
		self.store.ignore(key);
	}

	pub(crate) fn server_calls(&self) -> Vec<String> {
		self.server.borrow().clone()
	}

	pub(crate) fn effects(&self) -> Vec<String> {
		self.effects.borrow().clone()
	}
}

type Fails = Box<dyn Fn(&str) -> bool>;

pub(crate) struct Phone<'d> {
	pub(crate) device: &'d Device,
	pub(crate) steps: &'d Steps,
	fails: Fails,
	pub(crate) unfinished: RefCell<Vec<String>>,
	pub(crate) scheduled_retry: RefCell<Option<i64>>,
	pub(crate) retried_stop: RefCell<Option<Stop>>,
}

impl<'d> Phone<'d> {
	pub(crate) fn new(device: &'d Device, steps: &'d Steps) -> Phone<'d> {
		Phone::failing(device, steps, |_| false)
	}

	pub(crate) fn failing(
		device: &'d Device,
		steps: &'d Steps,
		fails: impl Fn(&str) -> bool + 'static,
	) -> Phone<'d> {
		Phone {
			device,
			steps,
			fails: Box::new(fails),
			unfinished: RefCell::new(Vec::new()),
			scheduled_retry: RefCell::new(None),
			retried_stop: RefCell::new(None),
		}
	}

	pub(crate) fn unfinished(&self) -> Vec<String> {
		self.unfinished.borrow().clone()
	}

	fn effect(&self, name: &str) -> Result<(), String> {
		self.shown_effect(name, name.to_owned())
	}

	fn shown_effect(&self, name: &str, shown: String) -> Result<(), String> {
		self.steps.step();
		if (self.fails)(name) {
			return Err(name.to_owned());
		}
		self.device.effects.borrow_mut().push(shown);
		Ok(())
	}
}

impl Shutdown for Phone<'_> {
	type Failure = String;

	fn abort_setup(&self) -> Result<(), String> {
		self.effect("abort setup")
	}

	fn cancel_jobs(&self) -> Result<(), String> {
		self.effect("cancel jobs")
	}

	fn unregister_distributor(&self, instance: &str) -> Result<(), String> {
		self.shown_effect(
			"unregister distributor",
			format!("unregister distributor {instance}"),
		)
	}

	fn schedule_orphan_cleanup(&self) -> Result<(), String> {
		self.effect("schedule orphan cleanup")
	}

	fn leave_relay(&self) -> Result<(), String> {
		self.effect("leave relay")
	}

	fn delete_orphans_promptly(&self) -> Result<(), String> {
		self.effect("attempt")
	}

	fn schedule_stop_retry(&self, retry: StopRetry<String>) {
		self.unfinished.borrow_mut().push(retry.failure);
		*self.scheduled_retry.borrow_mut() = Some(retry.due_seconds);
		*self.retried_stop.borrow_mut() = retry.stop;
	}
}

impl TokenRegistry for Phone<'_> {
	fn register(
		&self,
		token: &str,
		profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send {
		self.steps.step();
		let grindr = &self.device.grindr;
		grindr.calls.borrow_mut().push(format!("register {token}"));
		let answer = grindr.answer(profile_id).unwrap_or_else(|| {
			grindr
				.live
				.borrow_mut()
				.insert(token.to_owned(), profile_id.to_owned());
			RelayAnswer::Accepted
		});
		ready(answer)
	}

	fn unregister(
		&self,
		token: &str,
		profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send {
		self.steps.step();
		let grindr = &self.device.grindr;
		grindr
			.calls
			.borrow_mut()
			.push(format!("unregister {token}"));
		let answer = grindr.answer(profile_id).unwrap_or_else(|| {
			grindr.live.borrow_mut().remove(token);
			RelayAnswer::Accepted
		});
		ready(answer)
	}

	fn unregister_within(
		&self,
		token: &str,
		profile_id: &str,
		_limit_ms: i64,
	) -> impl Future<Output = Option<RelayAnswer>> + Send {
		let answer = ready_now(self.unregister(token, profile_id));
		ready(Some(answer))
	}
}

pub(crate) struct Process<'d> {
	pub(crate) phone: Phone<'d>,
	pub(crate) ledger: Ledger<Killable<'d>>,
	pub(crate) lane: GrindrLane,
	pub(crate) pending: PendingStop,
}

impl<'d> Process<'d> {
	pub(crate) fn start(phone: Phone<'d>) -> Process<'d> {
		let clock = Arc::clone(&phone.device.clock);
		let ledger = Ledger::new(
			Killable {
				store: &phone.device.store,
				steps: phone.steps,
			},
			move || clock.load(Ordering::SeqCst),
		);
		Process {
			phone,
			ledger,
			lane: GrindrLane::new(),
			pending: PendingStop::none(),
		}
	}

	pub(crate) fn kill_switch(
		&self,
	) -> KillSwitch<'_, Killable<'d>, Phone<'d>> {
		KillSwitch::in_process(&self.ledger, &self.phone, &self.pending)
	}

	pub(crate) fn server_call(
		&self,
		kill_switch: &KillSwitch<'_, Killable<'d>, Phone<'d>>,
		call: crate::stop::ServerCall,
	) -> bool {
		match StopGate::new(kill_switch).admit(call) {
			crate::stop::Admission::Open(call) => {
				self.phone.steps.step();
				self.phone
					.device
					.server
					.borrow_mut()
					.push(format!("{call:?}").to_lowercase());
				true
			}
			crate::stop::Admission::Refused(_) => false,
		}
	}
}

type AnswerSlot = Arc<Mutex<Option<RelayAnswer>>>;

pub(crate) struct HeldAnswer {
	answer: AnswerSlot,
}

impl Future for HeldAnswer {
	type Output = RelayAnswer;

	fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<RelayAnswer> {
		match *self.answer.lock().unwrap() {
			Some(answer) => Poll::Ready(answer),
			None => Poll::Pending,
		}
	}
}

#[derive(Default)]
pub(crate) struct HeldGrindr {
	pub(crate) calls: Mutex<Vec<String>>,
	held: Mutex<Vec<(String, AnswerSlot)>>,
	pub(crate) live: Mutex<BTreeSet<String>>,
	pub(crate) hold_registers: Mutex<bool>,
	pub(crate) hold_unregisters: Mutex<bool>,
	pub(crate) unregister_answer: Mutex<Option<RelayAnswer>>,
}

impl HeldGrindr {
	pub(crate) fn calls(&self) -> Vec<String> {
		self.calls.lock().unwrap().clone()
	}

	pub(crate) fn live(&self) -> BTreeSet<String> {
		self.live.lock().unwrap().clone()
	}

	pub(crate) fn release(&self, answer: RelayAnswer) {
		let held: Vec<_> = self.held.lock().unwrap().drain(..).collect();
		for (call, slot) in held {
			if answer == RelayAnswer::Accepted {
				self.land(&call);
			}
			*slot.lock().unwrap() = Some(answer);
		}
	}

	fn land(&self, call: &str) {
		let mut live = self.live.lock().unwrap();
		match call.split_once(' ') {
			Some(("register", token)) => {
				live.insert(token.to_owned());
			}
			Some(("unregister", token)) => {
				live.remove(token);
			}
			_ => {}
		}
	}

	fn answer(&self, call: String, held: bool) -> HeldAnswer {
		self.calls.lock().unwrap().push(call.clone());
		let slot = Arc::new(Mutex::new(None));
		if held {
			self.held.lock().unwrap().push((call, Arc::clone(&slot)));
		} else {
			let answer = if call.starts_with("unregister") {
				self.unregister_answer
					.lock()
					.unwrap()
					.unwrap_or(RelayAnswer::Accepted)
			} else {
				RelayAnswer::Accepted
			};
			if answer == RelayAnswer::Accepted {
				self.land(&call);
			}
			*slot.lock().unwrap() = Some(answer);
		}
		HeldAnswer { answer: slot }
	}
}

impl TokenRegistry for HeldGrindr {
	fn register(
		&self,
		token: &str,
		_profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send {
		let held = *self.hold_registers.lock().unwrap();
		self.answer(format!("register {token}"), held)
	}

	fn unregister(
		&self,
		token: &str,
		_profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send {
		let held = *self.hold_unregisters.lock().unwrap();
		self.answer(format!("unregister {token}"), held)
	}

	fn unregister_within(
		&self,
		token: &str,
		profile_id: &str,
		_limit_ms: i64,
	) -> impl Future<Output = Option<RelayAnswer>> + Send {
		let answer = self.unregister(token, profile_id);
		async move { Some(answer.await) }
	}
}

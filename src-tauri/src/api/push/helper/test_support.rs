use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::future::{pending, ready, Future};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use push_client::{
	Anchors, Answered, Confirm, Confirmation, Credential, CustomAnchors,
	OfficialAnchors, PushError, Record, Registration, ServerConfig, ServerKeys,
	Subscription, Transient, Update,
};
use push_gate::PushServer;
use push_helper_link::{HelperLedger, NotOpened, SealedLink, SetupId};
use relay_protocol::{
	damaged_ledger_edits, Edit, KillSwitch, Ledger, RelayCommitment, Stop,
	Store, Unwritten,
};

use tokio::sync::watch;

use super::relay::{
	Device, HelperKillSwitch, HelperShutdown, Home, LoadFailure, Notice, Relay,
};
use super::rules::{opening, Attempt};
use super::tokens::{
	Account, GrindrCalls, GrindrRegistry, Spawner, TokenRequest,
};
use super::HelperState;

pub(super) const NOW: i64 = 1_795_500_000;
pub(super) const PROFILE: &str = "1234";
pub(super) const FCM_TOKEN: &str = "fid:APA91bX";
pub(super) const P256DH: &str =
	"BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
pub(super) const APP_KEY: &str = "BTBZMqHH6r4Tts7J_aSIgg";
pub(super) fn test_relay_key() -> relay_protocol::RelayKey {
	relay_protocol::RelayKey::from_hex(RELAY_KEY).unwrap()
}

const RELAY_KEY: &str = concat!(
	"04",
	"60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb6",
	"7903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299",
);
pub(super) const CUSTOM_SERVER_URL: &str = "https://relay.example.org";
pub(super) const VAPID_KEY: &str =
	"BGD-1LolWp0xyWHrdMY1bWjASbiSO2H6bOZpYi5g8p-2eQP-EAi4vJmkGunpVii8ZPLxsgwtfp9Rd6PClNRGIpk";

pub(super) fn official_push_server() -> ServerConfig<'static> {
	ServerConfig {
		url: "https://push.opengrind.org",
		anchors: Anchors::Official(OfficialAnchors {
			attestation_root_sha256: "",
			approved_digests: &[],
			tokens_from: 0,
			project_id: "",
		}),
	}
}

pub(super) fn custom_push_server() -> ServerConfig<'static> {
	ServerConfig {
		url: CUSTOM_SERVER_URL,
		anchors: Anchors::Custom(CustomAnchors {
			relay_key: RELAY_KEY,
			vapid_key: VAPID_KEY,
			#[cfg(feature = "push-e2e")]
			extra_root: None,
		}),
	}
}

pub(super) fn custom_server_wire() -> serde_json::Value {
	serde_json::json!({
		"url": CUSTOM_SERVER_URL,
		"relayKey": RELAY_KEY,
		"vapidKey": VAPID_KEY,
	})
}

pub(super) const AWAITING_SETUP: &str = "00000000000000aa";
const READY_PAIRING: &str = concat!(
	r#"{"nextLookup":0,"pairing":{"current":{"account":"AAECAwQFBgcICQoLDA0ODw","#,
	r#""key":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8","received":1,"#,
	r#""sent":1,"server":"official"},"status":"ready"},"v":1}"#,
);

static GRINDR_LANE_USERS: tokio::sync::Mutex<()> =
	tokio::sync::Mutex::const_new(());

pub(super) async fn alone_in_the_grindr_lane(
) -> tokio::sync::MutexGuard<'static, ()> {
	GRINDR_LANE_USERS.lock().await
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
	mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
pub(super) struct Holds {
	live: AtomicUsize,
	begun: AtomicUsize,
	ended: AtomicUsize,
	unheld: AtomicUsize,
}

impl Holds {
	pub(super) fn begun(&self) -> usize {
		self.begun.load(Ordering::SeqCst)
	}

	pub(super) fn ended(&self) -> usize {
		self.ended.load(Ordering::SeqCst)
	}

	pub(super) fn live(&self) -> usize {
		self.live.load(Ordering::SeqCst)
	}

	pub(super) fn unheld(&self) -> usize {
		self.unheld.load(Ordering::SeqCst)
	}

	pub(super) fn forget_unheld(&self) {
		self.unheld.store(0, Ordering::SeqCst);
	}

	fn note(&self) {
		if self.live() == 0 {
			self.unheld.fetch_add(1, Ordering::SeqCst);
		}
	}
}

pub(super) struct FakeHold(Arc<Holds>);

impl Drop for FakeHold {
	fn drop(&mut self) {
		self.0.live.fetch_sub(1, Ordering::SeqCst);
		self.0.ended.fetch_add(1, Ordering::SeqCst);
	}
}

#[derive(Default)]
pub(super) struct Shelf {
	holds: Arc<Holds>,
	values: Mutex<BTreeMap<String, Edit>>,
	refusing: AtomicBool,
	refused_key: Mutex<Option<&'static str>>,
	damaged: AtomicBool,
	opened: AtomicUsize,
}

impl Shelf {
	pub(super) fn refuse_writes(&self, refusing: bool) {
		self.refusing.store(refusing, Ordering::SeqCst);
	}

	pub(super) fn refuse_edits_of(&self, key: Option<&'static str>) {
		*locked(&self.refused_key) = key;
	}

	pub(super) fn damage(&self) {
		self.damaged.store(true, Ordering::SeqCst);
	}

	pub(super) fn opened(&self) -> usize {
		self.opened.load(Ordering::SeqCst)
	}

	fn writable(&self) -> Result<(), Unwritten> {
		self.holds.note();
		if self.refusing.load(Ordering::SeqCst) {
			return Err(Unwritten);
		}
		if self.damaged.swap(false, Ordering::SeqCst) {
			let mut values = locked(&self.values);
			values.clear();
			apply(&mut values, damaged_ledger_edits::<ShelfStore>(None, None));
		}
		Ok(())
	}
}

fn apply(values: &mut BTreeMap<String, Edit>, edits: Vec<Edit>) {
	for edit in edits {
		match &edit {
			Edit::Remove { key } => {
				values.remove(key);
			}
			Edit::PutString { key, .. }
			| Edit::PutLong { key, .. }
			| Edit::PutStrings { key, .. } => {
				values.insert(key.clone(), edit.clone());
			}
		}
	}
}

fn edited_key(edit: &Edit) -> &str {
	match edit {
		Edit::Remove { key }
		| Edit::PutString { key, .. }
		| Edit::PutLong { key, .. }
		| Edit::PutStrings { key, .. } => key,
	}
}

pub(super) struct ShelfStore(Arc<Shelf>);

impl Store for ShelfStore {
	fn keys(&self) -> BTreeSet<String> {
		locked(&self.0.values).keys().cloned().collect()
	}

	fn string(&self, key: &str) -> Option<String> {
		match locked(&self.0.values).get(key)? {
			Edit::PutString { value, .. } => Some(value.clone()),
			_ => None,
		}
	}

	fn long(&self, key: &str) -> Option<i64> {
		match locked(&self.0.values).get(key)? {
			Edit::PutLong { value, .. } => Some(*value),
			_ => None,
		}
	}

	fn strings(&self, key: &str) -> BTreeSet<String> {
		match locked(&self.0.values).get(key) {
			Some(Edit::PutStrings { values, .. }) => values.clone(),
			_ => BTreeSet::new(),
		}
	}

	fn contains(&self, key: &str) -> bool {
		locked(&self.0.values).contains_key(key)
	}

	fn edit(&self, edits: Vec<Edit>) -> Result<(), Unwritten> {
		self.0.writable()?;
		if let Some(refused) = *locked(&self.0.refused_key) {
			if edits.iter().any(|edit| edited_key(edit) == refused) {
				return Err(Unwritten);
			}
		}
		apply(&mut locked(&self.0.values), edits);
		Ok(())
	}

	fn update<T>(
		&self,
		change: impl FnOnce(&Self) -> (Vec<Edit>, T),
	) -> Result<T, Unwritten> {
		self.0.writable()?;
		let (edits, done) = change(self);
		if !edits.is_empty() {
			self.edit(edits)?;
		}
		Ok(done)
	}

	fn damaged(&self) -> bool {
		self.0.damaged.load(Ordering::SeqCst)
	}
}

#[derive(Default)]
pub(super) struct Script {
	holds: Arc<Holds>,
	lookup_delay: Mutex<Duration>,
	unenroll_delay: Mutex<Duration>,
	lookups: Mutex<VecDeque<Result<Registration, PushError>>>,
	unenrolls: Mutex<VecDeque<Result<(), PushError>>>,
	unenrolls_of: Mutex<HashMap<String, VecDeque<Result<(), PushError>>>>,
	looked_up: Mutex<Vec<Record>>,
	unenrolled: Mutex<Vec<Record>>,
}

impl Script {
	pub(super) fn delay_lookups(&self, delay: Duration) {
		*locked(&self.lookup_delay) = delay;
	}

	pub(super) fn delay_unenrolls(&self, delay: Duration) {
		*locked(&self.unenroll_delay) = delay;
	}

	pub(super) fn answer_lookup(
		&self,
		answer: Result<Registration, PushError>,
	) {
		locked(&self.lookups).push_back(answer);
	}

	pub(super) fn answer_unenroll(&self, answer: Result<(), PushError>) {
		locked(&self.unenrolls).push_back(answer);
	}

	pub(super) fn answer_unenroll_of(
		&self,
		p256dh: &str,
		answer: Result<(), PushError>,
	) {
		locked(&self.unenrolls_of)
			.entry(p256dh.to_owned())
			.or_default()
			.push_back(answer);
	}

	pub(super) fn looked_up(&self) -> Vec<Record> {
		locked(&self.looked_up).clone()
	}

	pub(super) fn unenrolled(&self) -> Vec<Record> {
		locked(&self.unenrolled).clone()
	}
}

fn unreached() -> PushError {
	PushError::Transient(Transient::Network)
}

pub(super) struct FakeServer(Arc<Script>);

impl FakeServer {
	fn looked_up(
		&self,
		record: &Record,
	) -> impl Future<Output = Result<Registration, PushError>> + Send {
		self.0.holds.note();
		locked(&self.0.looked_up).push(record.clone());
		let answer = locked(&self.0.lookups)
			.pop_front()
			.unwrap_or(Err(unreached()));
		let delay = *locked(&self.0.lookup_delay);
		async move {
			tokio::time::sleep(delay).await;
			answer
		}
	}
}

impl PushServer for FakeServer {
	fn keys(
		&self,
	) -> impl Future<Output = Result<ServerKeys, PushError>> + Send {
		ready(Err(unreached()))
	}

	fn enroll(
		&self,
		_subscription: &Subscription,
	) -> impl Future<Output = Result<(), PushError>> + Send {
		ready(Err(unreached()))
	}

	fn confirm(
		&self,
		_confirm: Confirm<'_>,
	) -> impl Future<Output = Result<Confirmation, PushError>> + Send {
		ready(Err(unreached()))
	}

	fn lookup(
		&self,
		record: &Record,
	) -> impl Future<Output = Result<Registration, PushError>> + Send {
		self.looked_up(record)
	}

	fn lookup_answered(
		&self,
		record: &Record,
	) -> impl Future<Output = Answered<Registration>> + Send {
		let lookup = self.looked_up(record);
		async move {
			Answered {
				outcome: lookup.await,
				keys: None,
			}
		}
	}

	fn update(
		&self,
		_update: Update<'_>,
	) -> impl Future<Output = Result<(), PushError>> + Send {
		ready(Err(unreached()))
	}

	fn unenroll(
		&self,
		record: &Record,
	) -> impl Future<Output = Result<(), PushError>> + Send {
		self.0.holds.note();
		locked(&self.0.unenrolled).push(record.clone());
		let answer = locked(&self.0.unenrolls_of)
			.get_mut(&record.p256dh)
			.and_then(VecDeque::pop_front)
			.or_else(|| locked(&self.0.unenrolls).pop_front())
			.unwrap_or(Err(unreached()));
		let delay = *locked(&self.0.unenroll_delay);
		async move {
			tokio::time::sleep(delay).await;
			answer
		}
	}
}

pub(super) struct Grindr {
	holds: Arc<Holds>,
	signed_in: watch::Sender<Option<String>>,
	unknown: AtomicBool,
	status: Mutex<u16>,
	delay: Mutex<Duration>,
	sent: Mutex<Vec<(TokenRequest, Option<String>)>>,
	answered: AtomicUsize,
}

impl Default for Grindr {
	fn default() -> Grindr {
		Grindr {
			holds: Arc::default(),
			signed_in: watch::Sender::new(Some(PROFILE.to_owned())),
			unknown: AtomicBool::new(false),
			status: Mutex::new(200),
			delay: Mutex::new(Duration::ZERO),
			sent: Mutex::new(Vec::new()),
			answered: AtomicUsize::new(0),
		}
	}
}

impl Grindr {
	pub(super) fn sign_in(&self, profile_id: Option<&str>) {
		self.signed_in.send_replace(profile_id.map(str::to_owned));
	}

	pub(super) fn signed_in(&self) -> Option<String> {
		self.signed_in.borrow().clone()
	}

	pub(super) fn lose_the_client(&self, lost: bool) {
		self.unknown.store(lost, Ordering::SeqCst);
	}

	pub(super) fn set_status(&self, status: u16) {
		*locked(&self.status) = status;
	}

	pub(super) fn set_delay(&self, delay: Duration) {
		*locked(&self.delay) = delay;
	}

	pub(super) fn sent(&self) -> Vec<TokenRequest> {
		locked(&self.sent)
			.iter()
			.map(|(request, _)| request.clone())
			.collect()
	}

	pub(super) fn sent_while_signed_in(
		&self,
	) -> Vec<(TokenRequest, Option<String>)> {
		locked(&self.sent).clone()
	}

	pub(super) fn answered(&self) -> usize {
		self.answered.load(Ordering::SeqCst)
	}
}

#[derive(Clone, Default)]
pub(super) struct FakeGrindr(pub(super) Arc<Grindr>);

impl GrindrCalls for FakeGrindr {
	fn account(&self, profile_id: &str) -> Account {
		if self.0.unknown.load(Ordering::SeqCst) {
			return Account::Unknown;
		}
		match self.0.signed_in() {
			None => Account::SignedOut,
			Some(signed_in) if signed_in == profile_id => Account::Paired,
			Some(_) => Account::Changed,
		}
	}

	fn send(
		&self,
		request: TokenRequest,
	) -> impl Future<Output = Option<u16>> + Send {
		let grindr = Arc::clone(&self.0);
		async move {
			grindr.holds.note();
			let signed_in = grindr.signed_in();
			locked(&grindr.sent).push((request, signed_in));
			let delay = *locked(&grindr.delay);
			tokio::time::sleep(delay).await;
			grindr.answered.fetch_add(1, Ordering::SeqCst);
			Some(*locked(&grindr.status))
		}
	}

	fn left(&self, profile_id: &str) -> impl Future<Output = ()> + Send {
		let mut signed_in = self.0.signed_in.subscribe();
		let profile_id = profile_id.to_owned();
		async move {
			let left = signed_in
				.wait_for(|signed_in| {
					signed_in.as_deref() != Some(profile_id.as_str())
				})
				.await
				.is_ok();
			if !left {
				pending::<()>().await;
			}
		}
	}
}

#[derive(Clone, Copy, Default)]
pub(super) struct TokioSpawner;

impl Spawner for TokioSpawner {
	fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) {
		tokio::spawn(task);
	}
}

pub(super) struct Phone {
	home: &'static Home<FakeDevice>,
	pub(super) holds: Arc<Holds>,
	pub(super) shelf: Arc<Shelf>,
	pub(super) script: Arc<Script>,
	pub(super) grindr: FakeGrindr,
	pub(super) applicable: AtomicBool,
	pub(super) store_available: AtomicBool,
	pub(super) now: AtomicI64,
	started: tokio::time::Instant,
	pub(super) ledgers: Mutex<HashMap<String, HelperLedger>>,
	pub(super) installed: AtomicBool,
	pub(super) in_front: AtomicBool,
	pub(super) goes_missing: AtomicBool,
	pub(super) declines: AtomicBool,
	pub(super) openings: Mutex<VecDeque<Result<(), NotOpened>>>,
	pub(super) open_attempts: AtomicUsize,
	pub(super) opened: Mutex<Vec<SealedLink>>,
	pub(super) notices: Mutex<Vec<Notice>>,
	pub(super) published: Mutex<Vec<HelperState>>,
	pub(super) kept: Mutex<Option<Stop>>,
	pub(super) aborted: Mutex<Option<SetupId>>,
	pub(super) load_failure: Mutex<Option<LoadFailure>>,
	pub(super) store_fails: AtomicBool,
	pub(super) dropped_tokens: AtomicUsize,
	pub(super) dropped_records: AtomicUsize,
	pub(super) slow_holds: AtomicBool,
	pub(super) submitted: Mutex<Vec<i64>>,
	pub(super) push_server: Mutex<ServerConfig<'static>>,
}

#[derive(Clone)]
pub(super) struct FakeDevice(pub(super) Arc<Phone>);

impl FakeDevice {
	pub(super) fn new() -> FakeDevice {
		let holds = Arc::new(Holds::default());
		FakeDevice(Arc::new(Phone {
			home: Box::leak(Box::new(Home::new())),
			shelf: Arc::new(Shelf {
				holds: Arc::clone(&holds),
				..Shelf::default()
			}),
			script: Arc::new(Script {
				holds: Arc::clone(&holds),
				..Script::default()
			}),
			grindr: FakeGrindr(Arc::new(Grindr {
				holds: Arc::clone(&holds),
				..Grindr::default()
			})),
			holds,
			applicable: AtomicBool::new(true),
			store_available: AtomicBool::new(true),
			now: AtomicI64::new(NOW),
			started: tokio::time::Instant::now(),
			ledgers: Mutex::new(HashMap::new()),
			installed: AtomicBool::new(true),
			in_front: AtomicBool::new(true),
			goes_missing: AtomicBool::new(false),
			declines: AtomicBool::new(false),
			openings: Mutex::new(VecDeque::new()),
			open_attempts: AtomicUsize::new(0),
			opened: Mutex::new(Vec::new()),
			notices: Mutex::new(Vec::new()),
			published: Mutex::new(Vec::new()),
			kept: Mutex::new(None),
			aborted: Mutex::new(None),
			load_failure: Mutex::new(None),
			store_fails: AtomicBool::new(false),
			dropped_tokens: AtomicUsize::new(0),
			dropped_records: AtomicUsize::new(0),
			slow_holds: AtomicBool::new(false),
			submitted: Mutex::new(Vec::new()),
			push_server: Mutex::new(official_push_server()),
		}))
	}

	pub(super) fn sign_in(&self, profile_id: Option<&str>) {
		self.0.grindr.0.sign_in(profile_id);
	}

	pub(super) fn relay(&self) -> &'static Relay<FakeDevice> {
		self.0.home.relay(self).unwrap()
	}

	pub(super) fn ready_pairing(&self) -> HelperLedger {
		HelperLedger::from_stored(READY_PAIRING.as_bytes()).unwrap()
	}

	pub(super) fn awaiting_token(&self) {
		let stored = READY_PAIRING
			.replace("\"status\":\"ready\"", "\"status\":\"registering\"")
			.replace("\"pairing\"", &format!("\"setup\":\"{AWAITING_SETUP}\",\"pairing\""))
			.replace(
				"{\"nextLookup\"",
				&format!(
					"{{\"awaitingToken\":{{\"appKey\":\"{APP_KEY}\",\"p256dh\":\"{P256DH}\",\"relayKey\":\"{RELAY_KEY}\"}},\"nextLookup\""
				),
			);
		let ledger = HelperLedger::from_stored(stored.as_bytes()).unwrap();
		locked(&self.0.ledgers).insert(PROFILE.to_owned(), ledger);
	}

	pub(super) fn paired(&self, fcm_token: Option<&str>) {
		self.relay()
			.ledger
			.commit(&RelayCommitment {
				instance: "official".to_owned(),
				relay_key_hex: RELAY_KEY.to_owned(),
				profile_id: PROFILE.to_owned(),
				fcm_token: fcm_token.map(str::to_owned),
				to: None,
				p256dh: P256DH.to_owned(),
				credential: Credential::AppKey(APP_KEY.to_owned()),
				resync_ts: NOW,
			})
			.unwrap();
		locked(&self.0.ledgers)
			.insert(PROFILE.to_owned(), self.ready_pairing());
	}

	pub(super) fn ledger(&self) -> HelperLedger {
		locked(&self.0.ledgers)
			.get(PROFILE)
			.cloned()
			.unwrap_or_default()
	}

	pub(super) fn notices(&self) -> Vec<Notice> {
		locked(&self.0.notices).clone()
	}

	pub(super) fn last_published(&self) -> Option<HelperState> {
		locked(&self.0.published).last().copied()
	}

	pub(super) fn kept(&self) -> Option<Stop> {
		*locked(&self.0.kept)
	}

	pub(super) fn submitted(&self) -> Vec<i64> {
		locked(&self.0.submitted).clone()
	}
}

impl Device for FakeDevice {
	type Store = ShelfStore;
	type Registry = GrindrRegistry<FakeGrindr, TokioSpawner>;
	type Server = FakeServer;
	type Spawner = TokioSpawner;
	type Hold = FakeHold;

	fn home(&self) -> &'static Home<FakeDevice> {
		self.0.home
	}

	fn applicable(&self) -> bool {
		self.0.applicable.load(Ordering::SeqCst)
	}

	fn open_store(&self) -> Option<ShelfStore> {
		if !self.0.store_available.load(Ordering::SeqCst) {
			return None;
		}
		self.0.shelf.opened.fetch_add(1, Ordering::SeqCst);
		Some(ShelfStore(Arc::clone(&self.0.shelf)))
	}

	fn registry(&self) -> GrindrRegistry<FakeGrindr, TokioSpawner> {
		GrindrRegistry {
			calls: self.0.grindr.clone(),
			spawner: TokioSpawner,
		}
	}

	fn server(&self) -> Option<FakeServer> {
		Some(FakeServer(Arc::clone(&self.0.script)))
	}

	fn push_server(&self) -> ServerConfig<'static> {
		*locked(&self.0.push_server)
	}

	fn spawner(&self) -> TokioSpawner {
		TokioSpawner
	}

	fn kill_switch(
		&self,
		ledger: &'static Ledger<ShelfStore>,
		shutdown: &'static HelperShutdown,
	) -> HelperKillSwitch<ShelfStore> {
		KillSwitch::isolated(ledger, shutdown)
	}

	fn hold(&self) -> impl Future<Output = FakeHold> + Send {
		let holds = Arc::clone(&self.0.holds);
		let slow = self.0.slow_holds.load(Ordering::SeqCst);
		async move {
			if slow {
				tokio::task::yield_now().await;
			}
			holds.begun.fetch_add(1, Ordering::SeqCst);
			holds.live.fetch_add(1, Ordering::SeqCst);
			FakeHold(holds)
		}
	}

	fn now_seconds(&self) -> i64 {
		self.0.now.load(Ordering::SeqCst)
	}

	fn monotonic_ms(&self) -> i64 {
		i64::try_from(self.0.started.elapsed().as_millis()).unwrap_or(i64::MAX)
	}

	fn signed_in_profile(&self) -> Option<String> {
		self.0.grindr.0.signed_in()
	}

	fn load(&self, profile_id: &str) -> Result<HelperLedger, LoadFailure> {
		if let Some(failure) = *locked(&self.0.load_failure) {
			return Err(failure);
		}
		Ok(locked(&self.0.ledgers)
			.get(profile_id)
			.cloned()
			.unwrap_or_default())
	}

	fn store(&self, profile_id: &str, ledger: &HelperLedger) -> bool {
		if self.0.store_fails.load(Ordering::SeqCst) {
			return false;
		}
		*locked(&self.0.load_failure) = None;
		locked(&self.0.ledgers).insert(profile_id.to_owned(), ledger.clone());
		true
	}

	fn forget(&self, profile_id: &str) -> bool {
		locked(&self.0.ledgers).remove(profile_id);
		true
	}

	fn helper_installed(&self) -> impl Future<Output = bool> + Send {
		ready(self.0.installed.load(Ordering::SeqCst))
	}

	fn open(
		&self,
		link: SealedLink,
	) -> impl Future<Output = Result<(), NotOpened>> + Send {
		self.0.open_attempts.fetch_add(1, Ordering::SeqCst);
		if self.0.goes_missing.load(Ordering::SeqCst) {
			self.0.installed.store(false, Ordering::SeqCst);
		}
		let installed = self.0.installed.load(Ordering::SeqCst);
		let in_front = self.0.in_front.load(Ordering::SeqCst);
		let declined = self.0.declines.load(Ordering::SeqCst);
		let opened = installed && in_front && !declined;
		if opened {
			locked(&self.0.opened).push(link);
		}
		let scripted = locked(&self.0.openings).pop_front();
		ready(scripted.unwrap_or_else(|| {
			opening(Attempt {
				opened,
				in_front,
				installed,
			})
		}))
	}

	fn notify(&self, notice: Notice) {
		locked(&self.0.notices).push(notice);
	}

	fn publish(&self, state: HelperState) {
		locked(&self.0.published).push(state);
	}

	fn kept_stop(&self) -> Option<Stop> {
		*locked(&self.0.kept)
	}

	fn keep_stop(&self, stop: Option<Stop>) {
		*locked(&self.0.kept) = stop;
	}

	fn aborted_setup(&self) -> Option<SetupId> {
		*locked(&self.0.aborted)
	}

	fn mark_aborted_setup(&self, setup: Option<SetupId>) {
		*locked(&self.0.aborted) = setup;
	}

	fn submit_refresh(&self, due_seconds: i64) {
		locked(&self.0.submitted).push(due_seconds);
	}

	fn tokens_dropped(&self, count: usize) {
		self.0.dropped_tokens.fetch_add(count, Ordering::SeqCst);
	}

	fn records_dropped(&self, count: usize) {
		self.0.dropped_records.fetch_add(count, Ordering::SeqCst);
	}
}

#[derive(Default)]
pub(crate) struct Releases(Mutex<Vec<(Option<String>, tokio::time::Instant)>>);

impl Releases {
	pub(super) fn note(
		&self,
		ended: Option<&str>,
		deadline: tokio::time::Instant,
	) {
		locked(&self.0).push((ended.map(str::to_owned), deadline));
	}

	pub(crate) fn accounts(&self) -> Vec<Option<String>> {
		locked(&self.0)
			.iter()
			.map(|(ended, _)| ended.clone())
			.collect()
	}

	pub(crate) fn deadlines(&self) -> Vec<tokio::time::Instant> {
		locked(&self.0)
			.iter()
			.map(|(_, deadline)| *deadline)
			.collect()
	}
}

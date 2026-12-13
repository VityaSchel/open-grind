use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::future::{ready, Future};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use push_client::{
	Answered, Confirm, Confirmation, PushError, Record, Registration,
	ServerKeys, Subscription, Transient, Update, VapidKey,
};
use push_gate::PushServer;
use push_store::{
	Group, Preference, Preferences, Proof, Unavailable, Vault,
	PUSH_KEY_DIRECTORY,
};
use relay_protocol::fixtures::{
	padded, sealed_to, signed_by, REFERENCE_PUBLIC, REFERENCE_SCALAR,
};
use relay_protocol::{
	generate_keys, KillSwitch, Ledger, RelayAnswer, RelayKey, TokenRegistry,
	UaKeys,
};
use serde_json::Value;

use super::flow::{
	Choices, Device, DirectKillSwitch, DirectShutdown, DirectStore, Home,
	WakeNotice,
};
use crate::api::push::helper::tokens::Spawner;

pub(super) const NOW: i64 = 1_793_000_000;
pub(super) const PROFILE: &str = "222";
pub(super) const DEVICE_TOKEN: &str =
	"5f2c9a0e5f2c9a0e5f2c9a0e5f2c9a0e5f2c9a0e5f2c9a0e5f2c9a0e5f2c9a0e";
pub(super) const OTHER_DEVICE_TOKEN: &str =
	"7a1b2c3d7a1b2c3d7a1b2c3d7a1b2c3d7a1b2c3d7a1b2c3d7a1b2c3d7a1b2c3d";
pub(super) const FCM_TOKEN: &str = "fid:APA91bX";
pub(super) const PROOF_CODE: &str = "q83vEjRWeJCrze8SNFZ4kA";
pub(super) const OFFICIAL_SERVER: &str = "https://push.opengrind.org";
pub(super) const CUSTOM_SERVER: &str = "https://push.example.net";

pub(super) fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
	mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Default)]
pub(super) struct SharedVault(Arc<Mutex<BTreeMap<String, Vec<u8>>>>);

impl Vault for SharedVault {
	fn read(&self, account: &str) -> Result<Option<Vec<u8>>, Unavailable> {
		Ok(locked(&self.0).get(account).cloned())
	}

	fn write(&self, account: &str, secret: &[u8]) -> Result<(), Unavailable> {
		locked(&self.0).insert(account.to_owned(), secret.to_vec());
		Ok(())
	}

	fn delete(&self, account: &str) -> Result<(), Unavailable> {
		locked(&self.0).remove(account);
		Ok(())
	}
}

#[derive(Clone, Default)]
pub(super) struct SharedPreferences(Arc<Mutex<BTreeMap<String, Preference>>>);

impl Preferences for SharedPreferences {
	fn keys(&self) -> BTreeSet<String> {
		locked(&self.0).keys().cloned().collect()
	}

	fn contains(&self, key: &str) -> bool {
		locked(&self.0).contains_key(key)
	}

	fn text(&self, key: &str) -> Option<String> {
		match locked(&self.0).get(key)? {
			Preference::Text(text) => Some(text.clone()),
			_ => None,
		}
	}

	fn number(&self, key: &str) -> Option<i64> {
		match locked(&self.0).get(key)? {
			Preference::Number(number) => Some(*number),
			_ => None,
		}
	}

	fn flag(&self, key: &str) -> Option<bool> {
		match locked(&self.0).get(key)? {
			Preference::Flag(flag) => Some(*flag),
			_ => None,
		}
	}

	fn list(&self, key: &str) -> Option<Vec<String>> {
		match locked(&self.0).get(key)? {
			Preference::List(list) => Some(list.clone()),
			_ => None,
		}
	}

	fn put(&self, key: &str, value: Preference) {
		locked(&self.0).insert(key.to_owned(), value);
	}

	fn remove(&self, key: &str) {
		locked(&self.0).remove(key);
	}
}

pub(super) fn server_keys(relay_key: RelayKey) -> ServerKeys {
	let vapid = generate_keys().unwrap();
	ServerKeys {
		relay_key,
		vapid_key: VapidKey::from_base64url(&vapid.p256dh()).unwrap(),
	}
}

pub(super) fn first_boot() -> ServerKeys {
	server_keys(RelayKey::from_hex(REFERENCE_PUBLIC).unwrap())
}

pub(super) fn other_boot() -> ServerKeys {
	let point = generate_keys().unwrap();
	server_keys(RelayKey::from_bytes(point.public_key()).unwrap())
}

pub(super) fn unavailable() -> PushError {
	PushError::Transient(Transient::Unavailable { retry_after: None })
}

#[derive(Default)]
pub(super) struct Script {
	pub(super) keys: Mutex<VecDeque<Result<ServerKeys, PushError>>>,
	pub(super) enrolls: Mutex<VecDeque<Result<(), PushError>>>,
	pub(super) confirms: Mutex<VecDeque<Result<Confirmation, PushError>>>,
	pub(super) lookups: Mutex<VecDeque<Answered<Registration>>>,
	pub(super) unenrolls: Mutex<VecDeque<Result<(), PushError>>>,
	pub(super) prove: AtomicBool,
	pub(super) enroll_down: AtomicBool,
	pub(super) enrolled: Mutex<Vec<Subscription>>,
	pub(super) confirmed: Mutex<Vec<String>>,
	pub(super) looked_up: Mutex<Vec<Record>>,
	pub(super) unenrolled: Mutex<Vec<Record>>,
}

pub(super) struct FakeServer {
	script: Arc<Script>,
	phone: Arc<Inner>,
}

impl PushServer for FakeServer {
	fn keys(
		&self,
	) -> impl Future<Output = Result<ServerKeys, PushError>> + Send {
		ready(
			locked(&self.script.keys)
				.pop_front()
				.unwrap_or(Err(unavailable())),
		)
	}

	fn enroll(
		&self,
		subscription: &Subscription,
	) -> impl Future<Output = Result<(), PushError>> + Send {
		locked(&self.script.enrolled).push(subscription.clone());
		let answer = if self.script.enroll_down.load(Ordering::SeqCst) {
			Err(unavailable())
		} else {
			locked(&self.script.enrolls).pop_front().unwrap_or(Ok(()))
		};
		if answer.is_ok() && self.script.prove.load(Ordering::SeqCst) {
			self.phone
				.store()
				.store_proof(Proof {
					p256dh: &subscription.p256dh,
					code: PROOF_CODE,
				})
				.ok();
		}
		ready(answer)
	}

	fn confirm(
		&self,
		confirm: Confirm<'_>,
	) -> impl Future<Output = Result<Confirmation, PushError>> + Send {
		locked(&self.script.confirmed).push(confirm.code.to_owned());
		ready(
			locked(&self.script.confirms)
				.pop_front()
				.unwrap_or(Ok(Confirmation::Token(FCM_TOKEN.to_owned()))),
		)
	}

	fn lookup(
		&self,
		_record: &Record,
	) -> impl Future<Output = Result<Registration, PushError>> + Send {
		ready(Err(unavailable()))
	}

	fn lookup_answered(
		&self,
		record: &Record,
	) -> impl Future<Output = Answered<Registration>> + Send {
		locked(&self.script.looked_up).push(record.clone());
		ready(
			locked(&self.script.lookups)
				.pop_front()
				.unwrap_or(Answered {
					outcome: Err(unavailable()),
					keys: None,
				}),
		)
	}

	fn update(
		&self,
		_update: Update<'_>,
	) -> impl Future<Output = Result<(), PushError>> + Send {
		ready(Err(unavailable()))
	}

	fn unenroll(
		&self,
		record: &Record,
	) -> impl Future<Output = Result<(), PushError>> + Send {
		locked(&self.script.unenrolled).push(record.clone());
		ready(locked(&self.script.unenrolls).pop_front().unwrap_or(Ok(())))
	}
}

#[derive(Default)]
pub(super) struct Tokens {
	pub(super) registered: Mutex<Vec<String>>,
	pub(super) unregistered: Mutex<Vec<String>>,
}

#[derive(Clone)]
pub(super) struct FakeRegistry(Arc<Tokens>);

impl TokenRegistry for FakeRegistry {
	fn register(
		&self,
		token: &str,
		_profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send {
		locked(&self.0.registered).push(token.to_owned());
		ready(RelayAnswer::Accepted)
	}

	fn unregister(
		&self,
		token: &str,
		_profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send {
		locked(&self.0.unregistered).push(token.to_owned());
		ready(RelayAnswer::Accepted)
	}

	fn unregister_within(
		&self,
		token: &str,
		_profile_id: &str,
		_limit_ms: i64,
	) -> impl Future<Output = Option<RelayAnswer>> + Send {
		locked(&self.0.unregistered).push(token.to_owned());
		ready(Some(RelayAnswer::Accepted))
	}
}

#[derive(Clone, Copy)]
pub(super) struct TokioSpawner;

impl Spawner for TokioSpawner {
	fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) {
		tokio::spawn(task);
	}
}

pub(super) struct Inner {
	home: &'static Home<FakeDevice>,
	directory: PathBuf,
	vault: SharedVault,
	preferences: SharedPreferences,
	pub(super) script: Arc<Script>,
	pub(super) tokens: Arc<Tokens>,
	pub(super) applicable: AtomicBool,
	pub(super) device_token: Mutex<Option<String>>,
	pub(super) signed_in: Mutex<Option<String>>,
	pub(super) now: AtomicI64,
	pub(super) choices: Mutex<Choices>,
	pub(super) wake_notice: Mutex<Option<WakeNotice>>,
	server_url: &'static str,
	server_change_notice: AtomicBool,
	pub(super) notices_shown: AtomicU64,
	pub(super) notices_withdrawn: AtomicU64,
	pub(super) cleared: AtomicU64,
	pub(super) submitted: Mutex<Vec<i64>>,
	started: tokio::time::Instant,
}

impl Inner {
	fn group(&self) -> Group<SharedVault, SharedPreferences> {
		Group {
			vault: self.vault.clone(),
			preferences: self.preferences.clone(),
			directory: self.directory.join(PUSH_KEY_DIRECTORY),
		}
	}

	fn store(&self) -> DirectStore<FakeDevice> {
		self.group().open_for_app().unwrap()
	}
}

impl Drop for Inner {
	fn drop(&mut self) {
		fs::remove_dir_all(&self.directory).ok();
	}
}

#[derive(Clone)]
pub(super) struct FakeDevice(pub(super) Arc<Inner>);

impl FakeDevice {
	pub(super) fn new() -> FakeDevice {
		static NEXT: AtomicU64 = AtomicU64::new(0);
		let directory = std::env::temp_dir().join(format!(
			"og-direct-{}-{}",
			std::process::id(),
			NEXT.fetch_add(1, Ordering::Relaxed)
		));
		fs::create_dir_all(&directory).unwrap();
		let script = Script::default();
		script.prove.store(true, Ordering::SeqCst);
		FakeDevice(Arc::new(Inner {
			home: Box::leak(Box::new(Home::new())),
			directory,
			vault: SharedVault::default(),
			preferences: SharedPreferences::default(),
			script: Arc::new(script),
			tokens: Arc::default(),
			applicable: AtomicBool::new(true),
			device_token: Mutex::new(Some(DEVICE_TOKEN.to_owned())),
			signed_in: Mutex::new(Some(PROFILE.to_owned())),
			now: AtomicI64::new(NOW),
			choices: Mutex::new(Choices {
				notifications: true,
				fast_source: Some(crate::api::push::FastSource::Relay),
				..Choices::default()
			}),
			wake_notice: Mutex::new(None),
			server_url: OFFICIAL_SERVER,
			server_change_notice: AtomicBool::new(false),
			notices_shown: AtomicU64::new(0),
			notices_withdrawn: AtomicU64::new(0),
			cleared: AtomicU64::new(0),
			submitted: Mutex::new(Vec::new()),
			started: tokio::time::Instant::now(),
		}))
	}

	pub(super) fn relaunched(&self, server_url: &'static str) -> FakeDevice {
		let before = &self.0;
		FakeDevice(Arc::new(Inner {
			home: Box::leak(Box::new(Home::new())),
			directory: before.directory.clone(),
			vault: before.vault.clone(),
			preferences: before.preferences.clone(),
			script: Arc::clone(&before.script),
			tokens: Arc::clone(&before.tokens),
			applicable: AtomicBool::new(true),
			device_token: Mutex::new(locked(&before.device_token).clone()),
			signed_in: Mutex::new(locked(&before.signed_in).clone()),
			now: AtomicI64::new(before.now.load(Ordering::SeqCst)),
			choices: Mutex::new(*locked(&before.choices)),
			wake_notice: Mutex::new(*locked(&before.wake_notice)),
			server_url,
			server_change_notice: AtomicBool::new(
				before.server_change_notice.load(Ordering::SeqCst),
			),
			notices_shown: AtomicU64::new(0),
			notices_withdrawn: AtomicU64::new(0),
			cleared: AtomicU64::new(0),
			submitted: Mutex::new(Vec::new()),
			started: tokio::time::Instant::now(),
		}))
	}

	pub(super) fn store(&self) -> DirectStore<FakeDevice> {
		self.0.store()
	}

	pub(super) fn script(&self) -> &Script {
		&self.0.script
	}

	pub(super) fn registered(&self) -> Vec<String> {
		locked(&self.0.tokens.registered).clone()
	}

	pub(super) fn unregistered(&self) -> Vec<String> {
		locked(&self.0.tokens.unregistered).clone()
	}

	pub(super) fn submitted(&self) -> Vec<i64> {
		locked(&self.0.submitted).clone()
	}

	pub(super) fn notices(&self) -> (u64, u64) {
		(
			self.0.notices_shown.load(Ordering::SeqCst),
			self.0.notices_withdrawn.load(Ordering::SeqCst),
		)
	}

	pub(super) fn record(&self, keys: &UaKeys, message: &Value) -> String {
		let signed =
			signed_by(message.to_string().as_bytes(), REFERENCE_SCALAR);
		STANDARD.encode(sealed_to(keys, &padded(&signed)))
	}
}

impl Device for FakeDevice {
	type Vault = SharedVault;
	type Preferences = SharedPreferences;
	type Registry = FakeRegistry;
	type Server = FakeServer;
	type Spawner = TokioSpawner;
	type Hold = ();

	fn home(&self) -> &'static Home<FakeDevice> {
		self.0.home
	}

	fn applicable(&self) -> bool {
		self.0.applicable.load(Ordering::SeqCst)
	}

	fn open_store(&self) -> Option<DirectStore<FakeDevice>> {
		Some(self.0.store())
	}

	fn registry(&self) -> FakeRegistry {
		FakeRegistry(Arc::clone(&self.0.tokens))
	}

	fn kill_switch(
		&self,
		ledger: &'static Ledger<DirectStore<FakeDevice>>,
		shutdown: &'static DirectShutdown,
	) -> DirectKillSwitch<FakeDevice> {
		KillSwitch::isolated(ledger, shutdown)
	}

	fn server(&self) -> Option<FakeServer> {
		Some(FakeServer {
			script: Arc::clone(&self.0.script),
			phone: Arc::clone(&self.0),
		})
	}

	fn server_url(&self) -> &'static str {
		self.0.server_url
	}

	fn spawner(&self) -> TokioSpawner {
		TokioSpawner
	}

	fn hold(&self) -> impl Future<Output = ()> + Send {
		ready(())
	}

	fn now_seconds(&self) -> i64 {
		self.0.now.load(Ordering::SeqCst)
	}

	fn monotonic_ms(&self) -> i64 {
		i64::try_from(self.0.started.elapsed().as_millis()).unwrap_or(i64::MAX)
	}

	fn random_fraction(&self) -> f64 {
		0.5
	}

	fn wait(&self, duration: Duration) -> impl Future<Output = ()> + Send {
		tokio::time::sleep(duration)
	}

	fn signed_in_profile(&self) -> Option<String> {
		locked(&self.0.signed_in).clone()
	}

	fn device_token(&self) -> impl Future<Output = Option<String>> + Send {
		ready(locked(&self.0.device_token).clone())
	}

	fn language(&self) -> Option<String> {
		Some("de".to_owned())
	}

	fn choices(&self) -> Choices {
		*locked(&self.0.choices)
	}

	fn save_choices(&self, choices: Choices) {
		*locked(&self.0.choices) = choices;
	}

	fn wake_notice(&self) -> Option<WakeNotice> {
		*locked(&self.0.wake_notice)
	}

	fn save_wake_notice(&self, notice: Option<WakeNotice>) {
		*locked(&self.0.wake_notice) = notice;
	}

	fn show_wake_notice(&self) {
		self.0.notices_shown.fetch_add(1, Ordering::SeqCst);
	}

	fn server_change_notice(&self) -> bool {
		self.0.server_change_notice.load(Ordering::SeqCst)
	}

	fn save_server_change_notice(&self, pending: bool) {
		self.0.server_change_notice.store(pending, Ordering::SeqCst);
	}

	fn withdraw_wake_notice(&self) {
		self.0.notices_withdrawn.fetch_add(1, Ordering::SeqCst);
	}

	fn clear_notifications(&self) {
		self.0.cleared.fetch_add(1, Ordering::SeqCst);
	}

	fn submit_refresh(&self, due_seconds: i64) {
		locked(&self.0.submitted).push(due_seconds);
	}
}

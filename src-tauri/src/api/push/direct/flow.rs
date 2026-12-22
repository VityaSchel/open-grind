use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use push_client::{
	Answered, Confirm, Confirmation, Conflict, Credential, Destination,
	PushError as ServerError, Record, Registration, ServerKeys, Subscription,
	Transient,
};
use push_gate::{Gated, GatedServer, PushServer};
use push_store::{
	Arrival, GroupStore, KeySlot, Opened, Preferences, Proof, PushSettings,
	Setup, Vault,
};
use relay_protocol::{
	generate_keys, is_fresh, CheckStart, CheckTrigger, Committing, Edit,
	KillSwitch, Ledger, LookupAnswer, Maintenance, ReenrollPlan, Registrar,
	RelayBreak as LedgerBreak, RelayCommitment, RelayKey, RelayMessage,
	RelayOutcome, RelayRecord, Retrying, Shutdown, Stop, StopRetry, Store,
	TokenRegistry, UnenrollAnswer, Unwritten, Upkeep, CHECK_INTERVAL_SECONDS,
	CHECK_SPACING_SECONDS, PROMPT_LIMIT_MS,
};
use tokio::sync::MutexGuard;
use tokio::time::Instant;

use crate::api::push::helper::tokens::{detached, within, Spawner};
use crate::api::push::{
	FastSource, PushCategory, PushError, PushMode, RelayBreak, RelayStatus,
	RelayStop,
};

const ENROLL_WINDOW_MS: i64 = 120_000;
const ENROLL_RETRY: Duration = Duration::from_secs(5);
const PROOF_WAIT_MS: i64 = 60_000;
const PROOF_POLL: Duration = Duration::from_millis(500);
const REGISTERING_POLLS: [Duration; 5] = [
	Duration::from_secs(2),
	Duration::from_secs(4),
	Duration::from_secs(8),
	Duration::from_secs(16),
	Duration::from_secs(32),
];
const LOCK_WAIT: Duration = Duration::from_secs(5);
const TOKEN_WAIT: Duration =
	Duration::from_millis(PROMPT_LIMIT_MS.unsigned_abs());
const CHECK_EVERY_SECONDS: i64 = 60 * 60;
const MESSAGES: &str = "messages";
const TAPS: &str = "taps";
const SERVER: &str = "server";
const LEGACY_SERVER: &str = "https://push.opengrind.org";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Choices {
	pub(super) notifications: bool,
	pub(super) mode: PushMode,
	pub(super) fast_source: Option<FastSource>,
}

impl Default for Choices {
	fn default() -> Choices {
		Choices {
			notifications: false,
			mode: PushMode::Fast,
			fast_source: None,
		}
	}
}

impl Choices {
	fn delivers(self) -> bool {
		self.notifications
			&& self.mode == PushMode::Fast
			&& self.fast_source == Some(FastSource::Relay)
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct WakeNotice {
	pub(super) shown: bool,
}

pub(super) type DirectStore<D> =
	GroupStore<<D as Device>::Vault, <D as Device>::Preferences>;

pub(super) type DirectKillSwitch<D> =
	KillSwitch<'static, DirectStore<D>, DirectShutdown>;

type DirectRegistrar<D> = Registrar<
	'static,
	DirectStore<D>,
	<D as Device>::Registry,
	DirectKillSwitch<D>,
>;

pub(super) trait Device: Clone + Send + Sync + 'static {
	type Vault: Vault + Send + Sync + 'static;
	type Preferences: Preferences + Send + Sync + 'static;
	type Registry: TokenRegistry + Send + Sync + 'static;
	type Server: PushServer + Send + Sync + 'static;
	type Spawner: Spawner;
	type Hold: Send + 'static;

	fn home(&self) -> &'static Home<Self>;

	fn applicable(&self) -> bool;

	fn open_store(&self) -> Option<DirectStore<Self>>;

	fn registry(&self) -> Self::Registry;

	fn kill_switch(
		&self,
		ledger: &'static Ledger<DirectStore<Self>>,
		shutdown: &'static DirectShutdown,
	) -> DirectKillSwitch<Self>;

	fn server(&self) -> Option<Self::Server>;

	fn server_url(&self) -> &'static str;

	fn spawner(&self) -> Self::Spawner;

	fn hold(&self) -> impl Future<Output = Self::Hold> + Send;

	fn now_seconds(&self) -> i64;

	fn monotonic_ms(&self) -> i64;

	fn random_fraction(&self) -> f64;

	fn wait(&self, duration: Duration) -> impl Future<Output = ()> + Send;

	fn signed_in_profile(&self) -> Option<String>;

	fn device_token(&self) -> impl Future<Output = Option<String>> + Send;

	fn language(&self) -> Option<String>;

	fn choices(&self) -> Choices;

	fn save_choices(&self, choices: Choices);

	fn wake_notice(&self) -> Option<WakeNotice>;

	fn save_wake_notice(&self, notice: Option<WakeNotice>);

	fn show_wake_notice(&self);

	fn server_change_notice(&self) -> bool;

	fn save_server_change_notice(&self, pending: bool);

	fn withdraw_wake_notice(&self);

	fn clear_notifications(&self);

	fn submit_refresh(&self, due_seconds: i64);
}

pub(super) struct DirectShutdown {
	abort: Box<dyn Fn() + Send + Sync>,
	disable: OnceLock<Box<dyn Fn() + Send + Sync>>,
	leave: Box<dyn Fn() + Send + Sync>,
	orphan_cleanup: OnceLock<Box<dyn Fn() + Send + Sync>>,
	prompt_deletion: OnceLock<Box<dyn Fn() + Send + Sync>>,
	stop_retry: Box<dyn Fn(StopRetry<Unwritten>) + Send + Sync>,
}

impl Shutdown for DirectShutdown {
	type Failure = Unwritten;

	fn abort_setup(&self) -> Result<(), Unwritten> {
		(self.abort)();
		Ok(())
	}

	fn cancel_jobs(&self) -> Result<(), Unwritten> {
		Ok(())
	}

	fn unregister_distributor(&self, _instance: &str) -> Result<(), Unwritten> {
		let disable = self.disable.get().ok_or(Unwritten)?;
		disable();
		Ok(())
	}

	fn schedule_orphan_cleanup(&self) -> Result<(), Unwritten> {
		let cleanup = self.orphan_cleanup.get().ok_or(Unwritten)?;
		cleanup();
		Ok(())
	}

	fn leave_relay(&self) -> Result<(), Unwritten> {
		(self.leave)();
		Ok(())
	}

	fn delete_orphans_promptly(&self) -> Result<(), Unwritten> {
		let deletion = self.prompt_deletion.get().ok_or(Unwritten)?;
		deletion();
		Ok(())
	}

	fn schedule_stop_retry(&self, retry: StopRetry<Unwritten>) {
		(self.stop_retry)(retry);
	}
}

pub(super) struct Relay<D: Device> {
	device: D,
	ledger: &'static Ledger<DirectStore<D>>,
	kill_switch: &'static DirectKillSwitch<D>,
	registrar: &'static DirectRegistrar<D>,
	server: Option<&'static D::Server>,
}

impl<D: Device> Relay<D> {
	fn open(device: &D) -> Option<&'static Relay<D>> {
		let store = device.open_store()?;
		let clock = device.clone();
		let ledger: &'static Ledger<DirectStore<D>> =
			Box::leak(Box::new(Ledger::new(store, move || {
				clock.now_seconds()
			})));
		let aborter = device.home();
		let leaver = device.clone();
		let retrier = device.clone();
		let shutdown: &'static DirectShutdown =
			Box::leak(Box::new(DirectShutdown {
				abort: Box::new(move || aborter.cancel()),
				disable: OnceLock::new(),
				leave: Box::new(move || {
					leaver.save_choices(Choices {
						fast_source: None,
						..leaver.choices()
					});
				}),
				orphan_cleanup: OnceLock::new(),
				prompt_deletion: OnceLock::new(),
				stop_retry: Box::new(move |retry| {
					retrier.submit_refresh(retry.due_seconds);
				}),
			}));
		let kill_switch: &'static DirectKillSwitch<D> =
			Box::leak(Box::new(device.kill_switch(ledger, shutdown)));
		let registry: &'static D::Registry =
			Box::leak(Box::new(device.registry()));
		let registrar: &'static DirectRegistrar<D> =
			Box::leak(Box::new(Registrar::new(ledger, registry, kill_switch)));
		let server =
			device.server().map(|server| &*Box::leak(Box::new(server)));
		let relay: &'static Relay<D> = Box::leak(Box::new(Relay {
			device: device.clone(),
			ledger,
			kill_switch,
			registrar,
			server,
		}));
		shutdown
			.disable
			.set(Box::new(move || {
				let store = relay.ledger.store();
				store.abandon_setup().ok();
				store.save_settings(&PushSettings {
					enabled: false,
					..store.settings()
				});
			}))
			.ok();
		shutdown
			.orphan_cleanup
			.set(Box::new(move || schedule_refresh(relay)))
			.ok();
		shutdown
			.prompt_deletion
			.set(Box::new(move || relay.delete_orphans_promptly()))
			.ok();
		relay.ledger.unretire().ok();
		relay.abandon_leftover_setup();
		relay.leave_changed_server();
		Some(relay)
	}

	fn leave_changed_server(&'static self) {
		let Some(paired_with) = self.paired_server() else {
			return;
		};
		if same_server(&paired_with, self.device.server_url()) {
			return;
		}
		if self.ledger.bar_unenrolls().is_err()
			|| self.ledger.forget(None).is_err()
		{
			return;
		}
		self.ledger.store().abandon_setup().ok();
		self.device.save_choices(Choices {
			mode: PushMode::Slow,
			fast_source: None,
			..self.device.choices()
		});
		self.device.save_server_change_notice(true);
		write_settings(self);
		wake_resolved(&self.device);
		if self.ledger.orphans().is_some() {
			self.delete_orphans_promptly();
		}
		schedule_refresh(self);
	}

	fn paired_server(&self) -> Option<String> {
		self.ledger.instance()?;
		Some(
			self.ledger
				.store()
				.string(SERVER)
				.unwrap_or_else(|| LEGACY_SERVER.to_owned()),
		)
	}

	fn abandon_leftover_setup(&self) {
		let store = self.ledger.store();
		let Ok(Some(keys)) = store.ua_keys(KeySlot::Setup) else {
			return;
		};
		let record = RelayRecord {
			p256dh: keys.p256dh(),
			credential: Credential::Auth(keys.auth()),
		};
		if self.ledger.queue_unenroll(&record).is_ok() {
			store.abandon_setup().ok();
		}
	}

	fn delete_orphans_promptly(&'static self) {
		self.device.spawner().spawn(async move {
			let _held = self.device.hold().await;
			let now_ms = || self.device.monotonic_ms();
			self.registrar.delete_orphans_promptly(&now_ms).await;
		});
	}

	fn gated(
		&self,
	) -> Option<GatedServer<'_, D::Server, DirectStore<D>, DirectShutdown>> {
		Some(GatedServer::new(self.server?, self.kill_switch))
	}
}

pub(super) struct Home<D: Device> {
	relay: Mutex<Option<&'static Relay<D>>>,
	flow: tokio::sync::Mutex<()>,
	cancelled: AtomicBool,
	device_token: Mutex<Option<String>>,
	run_due: Mutex<Option<i64>>,
}

impl<D: Device> Home<D> {
	pub(super) const fn new() -> Home<D> {
		Home {
			relay: Mutex::new(None),
			flow: tokio::sync::Mutex::const_new(()),
			cancelled: AtomicBool::new(false),
			device_token: Mutex::new(None),
			run_due: Mutex::new(None),
		}
	}

	fn relay(&self, device: &D) -> Option<&'static Relay<D>> {
		let mut opened =
			self.relay.lock().unwrap_or_else(PoisonError::into_inner);
		if let Some(relay) = *opened {
			return Some(relay);
		}
		let relay = Relay::open(device)?;
		*opened = Some(relay);
		Some(relay)
	}

	fn cancel(&self) {
		self.cancelled.store(true, Ordering::SeqCst);
	}

	fn cancelled(&self) -> bool {
		self.cancelled.load(Ordering::SeqCst)
	}

	fn note_device_token(&self, token: &str) -> bool {
		let mut known = self
			.device_token
			.lock()
			.unwrap_or_else(PoisonError::into_inner);
		let changed = known.as_deref() != Some(token);
		*known = Some(token.to_owned());
		changed
	}

	fn set_run_due(&self, due: Option<i64>) {
		*self.run_due.lock().unwrap_or_else(PoisonError::into_inner) = due;
	}

	fn run_due(&self) -> Option<i64> {
		*self.run_due.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn device_token(&self) -> Option<String> {
		self.device_token
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.clone()
	}
}

enum Reach<D: Device> {
	NotApplicable,
	Unavailable,
	Ready(&'static Relay<D>),
}

fn same_server(stored: &str, current: &str) -> bool {
	stored.trim_end_matches('/') == current.trim_end_matches('/')
}

fn reach<D: Device>(device: &D) -> Reach<D> {
	if !device.applicable() {
		return Reach::NotApplicable;
	}
	match device.home().relay(device) {
		Some(relay) => Reach::Ready(relay),
		None => Reach::Unavailable,
	}
}

fn ready<D: Device>(device: &D) -> Result<&'static Relay<D>, PushError> {
	match reach(device) {
		Reach::Ready(relay) => Ok(relay),
		Reach::NotApplicable => Err(PushError::UnsupportedPlatform),
		Reach::Unavailable => Err(PushError::Failed),
	}
}

async fn flow_lock<D: Device>(device: &D) -> Option<MutexGuard<'static, ()>> {
	tokio::time::timeout(LOCK_WAIT, device.home().flow.lock())
		.await
		.ok()
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Failure {
	Later(Option<i64>),
	Paused,
	Stopped(Stop),
	Cancelled,
	Refused(PushError),
}

impl Failure {
	fn reason(self) -> PushError {
		match self {
			Failure::Later(_) | Failure::Paused => {
				PushError::RelayServerUnavailable
			}
			Failure::Stopped(Stop::Outdated) => PushError::RelayServerOutdated,
			Failure::Stopped(Stop::Unverified | Stop::Damaged) => {
				PushError::RelayServerUnverified
			}
			Failure::Cancelled => PushError::RelayCancelled,
			Failure::Refused(reason) => reason,
		}
	}
}

struct Later {
	retry_after: Option<Duration>,
}

fn failure<D: Device>(
	relay: &Relay<D>,
	gated: Gated,
) -> Result<Later, Failure> {
	let error = match gated {
		Gated::Refused => return Ok(Later { retry_after: None }),
		Gated::Failed(error) => error,
	};
	if let Some(stop) = error.stop() {
		relay.kill_switch.fire_on(stop);
		return Err(Failure::Stopped(stop));
	}
	match error {
		ServerError::Paused => Err(Failure::Paused),
		ServerError::Transient(transient) => Ok(Later {
			retry_after: retry_after(transient),
		}),
		ServerError::Gone => Ok(Later { retry_after: None }),
		ServerError::CredentialRejected | ServerError::Request(_) => {
			Err(Failure::Refused(PushError::RelayServerRefused))
		}
		ServerError::DestinationRejected => {
			Err(Failure::Refused(PushError::RelayDestinationRejected))
		}
		ServerError::Conflict(Conflict::DestinationFull) => {
			Err(Failure::Refused(PushError::RelayDestinationFull))
		}
		ServerError::Conflict(Conflict::Exists) => {
			Err(Failure::Refused(PushError::RelayEnrollmentExists))
		}
		ServerError::Verification(_) => Err(Failure::Stopped(Stop::Unverified)),
	}
}

fn retry_after(transient: Transient) -> Option<Duration> {
	match transient {
		Transient::RateLimited { retry_after }
		| Transient::Unavailable { retry_after } => retry_after,
		Transient::Network
		| Transient::Timeout
		| Transient::Tls
		| Transient::Gate(_)
		| Transient::ServerError { .. }
		| Transient::UnexpectedStatus { .. }
		| Transient::MalformedResponse => None,
	}
}

pub(super) async fn status<D: Device>(device: &D) -> RelayStatus {
	let _held = device.hold().await;
	match reach(device) {
		Reach::Ready(relay) => relay_status(relay, None),
		Reach::NotApplicable | Reach::Unavailable => unpaired(),
	}
}

fn unpaired() -> RelayStatus {
	RelayStatus {
		paired: false,
		broken: None,
		stopped: None,
	}
}

fn relay_status<D: Device>(
	relay: &Relay<D>,
	stopped: Option<RelayStop>,
) -> RelayStatus {
	RelayStatus {
		paired: relay.ledger.paired(),
		broken: relay.ledger.broken().map(app_break),
		stopped,
	}
}

fn app_break(broken: LedgerBreak) -> RelayBreak {
	match broken {
		LedgerBreak::EndpointChanged => RelayBreak::EndpointChanged,
		LedgerBreak::Unregistered => RelayBreak::Unregistered,
		LedgerBreak::DistributorGone => RelayBreak::DistributorGone,
		LedgerBreak::RelayKeyChanged => RelayBreak::RelayKeyChanged,
		LedgerBreak::AccountChanged => RelayBreak::AccountChanged,
		LedgerBreak::RecordGone => RelayBreak::RecordGone,
		LedgerBreak::CredentialRejected => RelayBreak::CredentialRejected,
	}
}

fn taken_stop<D: Device>(relay: &Relay<D>) -> Option<RelayStop> {
	let stopped = relay.ledger.take_stop().ok().flatten().and_then(app_stop);
	if stopped.is_some() || !relay.device.server_change_notice() {
		return stopped;
	}
	relay.device.save_server_change_notice(false);
	Some(RelayStop::ServerChanged)
}

fn app_stop(stop: Stop) -> Option<RelayStop> {
	match stop {
		Stop::Unverified => Some(RelayStop::Unverified),
		Stop::Outdated => Some(RelayStop::Outdated),
		Stop::Damaged => None,
	}
}

pub(super) async fn enable<D: Device>(
	device: &D,
	profile_id: &str,
) -> Result<(), PushError> {
	let _held = device.hold().await;
	let _flow = device.home().flow.lock().await;
	let relay = ready(device)?;
	device.home().cancelled.store(false, Ordering::SeqCst);
	if !relay.kill_switch.settled() {
		return Err(PushError::RelayServerUnavailable);
	}
	let token = device
		.device_token()
		.await
		.ok_or(PushError::ApnsRegistrationFailed)?;
	device.home().note_device_token(&token);
	let gated = relay.gated().ok_or(PushError::Failed)?;
	let candidate = match gated.keys().await {
		Ok(keys) => keys,
		Err(error) => {
			let failure =
				failure(relay, error).err().unwrap_or(Failure::Later(None));
			return Err(failure.reason());
		}
	};
	let previous = relay.ledger.enrollment();
	enrolled(
		relay,
		Enrolling {
			profile_id,
			device_token: &token,
			candidate: &candidate,
		},
	)
	.await
	.map_err(Failure::reason)?;
	if let Some(previous) = previous {
		relay.ledger.queue_unenroll(&previous.record()).ok();
	}
	Ok(())
}

pub(super) fn cancel<D: Device>(device: &D) {
	device.home().cancel();
}

struct Enrolling<'a> {
	profile_id: &'a str,
	device_token: &'a str,
	candidate: &'a ServerKeys,
}

async fn enrolled<D: Device>(
	relay: &'static Relay<D>,
	enrolling: Enrolling<'_>,
) -> Result<(), Failure> {
	let store = relay.ledger.store();
	let keys = generate_keys().ok_or(Failure::Refused(PushError::Failed))?;
	store
		.begin_setup(Setup {
			keys: &keys,
			relay_key: &enrolling.candidate.relay_key,
		})
		.map_err(|_| Failure::Refused(PushError::Failed))?;
	let subscription = Subscription {
		to: Destination::Apns(enrolling.device_token.to_owned()),
		p256dh: keys.p256dh(),
		auth: keys.auth(),
	};
	let record = RelayRecord {
		p256dh: keys.p256dh(),
		credential: Credential::Auth(keys.auth()),
	};
	let confirmed = confirmed(relay, &subscription, enrolling.candidate).await;
	let token = match confirmed {
		Ok(token) => token,
		Err((failure, enrolled)) => {
			store.abandon_setup().ok();
			if enrolled {
				relay.ledger.queue_unenroll(&record).ok();
			}
			return Err(failure);
		}
	};
	let commitment = RelayCommitment {
		instance: relay.ledger.next_setup_instance().to_owned(),
		relay_key_hex: enrolling.candidate.relay_key.hex(),
		profile_id: enrolling.profile_id.to_owned(),
		fcm_token: Some(token),
		to: Some(enrolling.device_token.to_owned()),
		p256dh: keys.p256dh(),
		credential: Credential::Auth(keys.auth()),
		resync_ts: relay.device.now_seconds(),
	};
	let committed = match store.promotion() {
		Ok(Some(mut promotion)) => {
			promotion.push(Edit::PutString {
				key: SERVER.to_owned(),
				value: relay.device.server_url().to_owned(),
			});
			relay
				.ledger
				.commit_with(Committing {
					commitment: &commitment,
					also: promotion,
				})
				.is_ok()
		}
		Ok(None) | Err(_) => false,
	};
	if !committed {
		store.abandon_setup().ok();
		relay.ledger.queue_unenroll(&record).ok();
		return Err(Failure::Refused(PushError::Failed));
	}
	write_settings(relay);
	Ok(())
}

async fn confirmed<D: Device>(
	relay: &'static Relay<D>,
	subscription: &Subscription,
	candidate: &ServerKeys,
) -> Result<String, (Failure, bool)> {
	let device = &relay.device;
	let gated = relay.gated().ok_or((Failure::Later(None), false))?;
	let enroll_until = device.monotonic_ms().saturating_add(ENROLL_WINDOW_MS);
	loop {
		if device.home().cancelled() {
			return Err((Failure::Cancelled, false));
		}
		let Err(error) = gated.enroll(subscription).await else {
			break;
		};
		let later =
			failure(relay, error).map_err(|failure| (failure, false))?;
		let wait = later.retry_after.unwrap_or(ENROLL_RETRY).max(ENROLL_RETRY);
		let waited_until = device.monotonic_ms().saturating_add(
			i64::try_from(wait.as_millis()).unwrap_or(i64::MAX),
		);
		if waited_until > enroll_until {
			let asked_ms = later.retry_after.map(|asked| {
				i64::try_from(asked.as_millis()).unwrap_or(i64::MAX)
			});
			return Err((Failure::Later(asked_ms), false));
		}
		device.wait(wait).await;
	}
	let code = proof(relay, &subscription.p256dh)
		.await
		.map_err(|failure| (failure, false))?;
	let confirmation = gated
		.confirm(Confirm {
			subscription,
			code: &code,
		})
		.await;
	let confirmation = match confirmation {
		Ok(confirmation) => confirmation,
		Err(error) => {
			let failure =
				failure(relay, error).err().unwrap_or(Failure::Later(None));
			return Err((failure, false));
		}
	};
	match confirmation {
		Confirmation::Token(token) => Ok(token),
		Confirmation::Registering => registered(relay, subscription, candidate)
			.await
			.map_err(|failure| (failure, true)),
	}
}

async fn proof<D: Device>(
	relay: &Relay<D>,
	p256dh: &str,
) -> Result<String, Failure> {
	let device = &relay.device;
	let wait_until = device.monotonic_ms().saturating_add(PROOF_WAIT_MS);
	loop {
		if device.home().cancelled() {
			return Err(Failure::Cancelled);
		}
		if let Ok(Some(code)) = relay.ledger.store().take_proof(p256dh) {
			return Ok(code);
		}
		if device.monotonic_ms() >= wait_until {
			return Err(Failure::Later(None));
		}
		device.wait(PROOF_POLL).await;
	}
}

async fn registered<D: Device>(
	relay: &Relay<D>,
	subscription: &Subscription,
	candidate: &ServerKeys,
) -> Result<String, Failure> {
	let gated = relay.gated().ok_or(Failure::Later(None))?;
	let record = Record {
		p256dh: subscription.p256dh.clone(),
		credential: Credential::Auth(subscription.auth.clone()),
	};
	for delay in REGISTERING_POLLS {
		relay.device.wait(delay).await;
		let Ok(Answered { outcome, keys }) =
			gated.lookup_answered(&record).await
		else {
			continue;
		};
		let same_boot =
			keys.is_some_and(|keys| keys.relay_key == candidate.relay_key);
		match outcome {
			Ok(Registration::Ready(token)) if same_boot => return Ok(token),
			Ok(Registration::Ready(_) | Registration::Rejected) => {
				return Err(Failure::Later(None));
			}
			Ok(Registration::Registering) => {}
			Err(ServerError::Paused) => return Err(Failure::Paused),
			Err(error) => {
				if let Some(stop) = error.stop() {
					relay.kill_switch.fire_on(stop);
					return Err(Failure::Stopped(stop));
				}
			}
		}
	}
	Err(Failure::Later(None))
}

pub(super) async fn register<D: Device>(device: &D) -> Result<(), PushError> {
	let _held = device.hold().await;
	let relay = ready(device)?;
	if !relay.ledger.paired() {
		return Err(PushError::RelayUnpaired);
	}
	match relay.registrar.register().await {
		RelayOutcome::Done => Ok(()),
		RelayOutcome::Failed => Err(PushError::RelayRegisterFailed(None)),
		RelayOutcome::AccountChanged => Err(PushError::RelayAccountChanged),
		RelayOutcome::Unpaired => Err(PushError::RelayUnpaired),
	}
}

pub(super) async fn unregister<D: Device>(device: &D) -> Result<(), PushError> {
	let _held = device.hold().await;
	let relay = ready(device)?;
	relay.ledger.retire().ok();
	let registrar = relay.registrar;
	let unregistered = detached(&device.spawner(), async move {
		registrar.unregister_all().await
	});
	match within(TOKEN_WAIT, unregistered).await {
		Some(RelayOutcome::Done) => Ok(()),
		Some(_) | None => Err(PushError::RelayRegisterFailed(None)),
	}
}

pub(super) async fn forget<D: Device>(device: &D) -> Result<(), PushError> {
	let _held = device.hold().await;
	let _flow = device.home().flow.lock().await;
	let relay = ready(device)?;
	relay
		.ledger
		.forget(None)
		.map_err(|Unwritten| PushError::Failed)?;
	relay.ledger.store().abandon_setup().ok();
	write_settings(relay);
	wake_resolved(device);
	unenroll_queued(relay).await;
	schedule_refresh(relay);
	Ok(())
}

pub(super) async fn drop_orphans<D: Device>(
	device: &D,
) -> Result<(), PushError> {
	let _held = device.hold().await;
	let relay = ready(device)?;
	relay
		.ledger
		.drop_orphans(None)
		.map_err(|Unwritten| PushError::Failed)
}

pub(super) async fn maintain<D: Device>(
	device: &D,
	trigger: CheckTrigger,
) -> RelayStatus {
	let _held = device.hold().await;
	let Some(_flow) = flow_lock(device).await else {
		return status_now(device);
	};
	let Reach::Ready(relay) = reach(device) else {
		return unpaired();
	};
	relay.kill_switch.retried(None);
	check(relay, trigger).await;
	unenroll_queued(relay).await;
	tokens_settled(relay).await;
	write_settings(relay);
	schedule_refresh(relay);
	relay_status(relay, taken_stop(relay))
}

fn status_now<D: Device>(device: &D) -> RelayStatus {
	match reach(device) {
		Reach::Ready(relay) => relay_status(relay, None),
		Reach::NotApplicable | Reach::Unavailable => unpaired(),
	}
}

async fn tokens_settled<D: Device>(relay: &'static Relay<D>) {
	let registrar = relay.registrar;
	let device = relay.device.clone();
	let answer = if registration_pending(relay) {
		detached(&relay.device.spawner(), async move {
			let _held = device.hold().await;
			registrar.register().await
		})
	} else if relay.ledger.orphans_pending() {
		detached(&relay.device.spawner(), async move {
			let _held = device.hold().await;
			registrar.delete_orphans().await
		})
	} else {
		return;
	};
	within(TOKEN_WAIT, answer).await;
}

fn registration_pending<D: Device>(relay: &Relay<D>) -> bool {
	relay.device.choices().delivers()
		&& relay.ledger.registration_due()
		&& relay.ledger.broken().is_none()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cause {
	Gone,
	Moved,
}

async fn check<D: Device>(relay: &'static Relay<D>, trigger: CheckTrigger) {
	let device = &relay.device;
	let Some(gated) = relay.gated() else {
		return;
	};
	let Some(enrollment) = relay.ledger.enrollment() else {
		return;
	};
	let due_after = match (device.wake_notice(), relay.ledger.active_reenroll())
	{
		(None, None) => trigger,
		(Some(_), _) | (_, Some(_)) => CheckTrigger::Scheduled,
	};
	let moved = device
		.home()
		.device_token()
		.is_some_and(|token| enrollment.to.as_deref() != Some(token.as_str()));
	let moving = moved
		&& relay.kill_switch.settled()
		&& relay.ledger.target().is_some()
		&& (!relay.ledger.paused()
			|| relay.ledger.check_due(spacing_of(due_after)));
	if moving {
		reenroll(
			relay,
			Reenrolling {
				cause: Cause::Moved,
				candidate: None,
				trigger,
			},
		)
		.await;
		return;
	}
	let maintenance = Maintenance::new(relay.kill_switch);
	let target = match maintenance.start_check(due_after) {
		CheckStart::Skip(_) => return,
		CheckStart::Lookup(target) => target,
	};
	let record = Record {
		p256dh: target.enrollment.p256dh.clone(),
		credential: target.enrollment.credential.clone(),
	};
	let looked_up = gated.lookup_answered(&record).await;
	let (answer, keys) = lookup_answer(relay, looked_up, &target.relay_key);
	let answered_ready = matches!(answer, LookupAnswer::Ready(_));
	let asked_ms = match &answer {
		LookupAnswer::Retry { after_seconds } => {
			after_seconds.map(|seconds| seconds.saturating_mul(1_000))
		}
		_ => None,
	};
	match maintenance.looked_up(&target, answer) {
		Upkeep::Done if answered_ready => {
			end_run(relay);
			wake_resolved(device);
		}
		Upkeep::Adopt(token) => {
			relay.registrar.adopt(&target, &token).await;
			end_run(relay);
			wake_resolved(device);
		}
		Upkeep::Gone => {
			reenroll(
				relay,
				Reenrolling {
					cause: Cause::Gone,
					candidate: keys,
					trigger,
				},
			)
			.await;
		}
		Upkeep::Retry => {
			try_again(relay, asked_ms);
			notice_failed_wake(device, trigger);
		}
		Upkeep::Paused => try_again(relay, None),
		Upkeep::Done | Upkeep::Stop(_) => {}
	}
}

fn try_again<D: Device>(relay: &Relay<D>, asked_ms: Option<i64>) {
	let device = &relay.device;
	let Some(run) = relay.ledger.active_reenroll() else {
		return;
	};
	let now_seconds = device.now_seconds();
	let plan = ReenrollPlan::new(|| device.random_fraction());
	match plan.retry_delay_ms(Retrying {
		run,
		asked_ms,
		now_seconds,
	}) {
		Some(delay_ms) => {
			relay.ledger.reenroll_tried(&run).ok();
			let due = now_seconds.saturating_add(delay_ms / 1_000);
			device.home().set_run_due(Some(due));
			device.submit_refresh(due);
		}
		None => end_run(relay),
	}
}

fn end_run<D: Device>(relay: &Relay<D>) {
	if let Some(run) = relay.ledger.reenroll_run() {
		relay.ledger.end_reenroll(&run).ok();
	}
	relay.device.home().set_run_due(None);
}

fn lookup_answer<D: Device>(
	relay: &Relay<D>,
	looked_up: Result<Answered<Registration>, Gated>,
	pinned: &RelayKey,
) -> (LookupAnswer, Option<ServerKeys>) {
	let Ok(Answered { outcome, keys }) = looked_up else {
		return (
			LookupAnswer::Retry {
				after_seconds: None,
			},
			None,
		);
	};
	let other_boot =
		keys.as_ref().is_some_and(|keys| keys.relay_key != *pinned);
	let answer = match outcome {
		Ok(Registration::Ready(_)) if other_boot => LookupAnswer::Gone,
		Ok(Registration::Ready(token)) => LookupAnswer::Ready(Some(token)),
		Ok(Registration::Registering) => LookupAnswer::Registering,
		Ok(Registration::Rejected) => LookupAnswer::Rejected,
		Err(error) => {
			if let Some(stop) = error.stop() {
				relay.kill_switch.fire_on(stop);
			}
			match error {
				ServerError::Paused => LookupAnswer::Paused,
				ServerError::Gone => LookupAnswer::Gone,
				ServerError::CredentialRejected => {
					LookupAnswer::CredentialRejected
				}
				ServerError::Verification(_) => match error.stop() {
					Some(Stop::Outdated) => LookupAnswer::Outdated,
					Some(_) | None => LookupAnswer::Unverified,
				},
				ServerError::Transient(transient) => LookupAnswer::Retry {
					after_seconds: retry_after(transient).map(|wait| {
						i64::try_from(wait.as_secs()).unwrap_or(i64::MAX)
					}),
				},
				ServerError::Request(_)
				| ServerError::DestinationRejected
				| ServerError::Conflict(_) => LookupAnswer::Refused,
			}
		}
	};
	(answer, keys)
}

struct Reenrolling {
	cause: Cause,
	candidate: Option<ServerKeys>,
	trigger: CheckTrigger,
}

fn spacing_of(trigger: CheckTrigger) -> i64 {
	match trigger {
		CheckTrigger::AppOpened => CHECK_INTERVAL_SECONDS,
		CheckTrigger::Scheduled => CHECK_SPACING_SECONDS,
	}
}

fn paused_by_the_server<D: Device>(relay: &Relay<D>) {
	relay.ledger.pause().ok();
	relay.ledger.record_checked().ok();
}

async fn reenroll<D: Device>(
	relay: &'static Relay<D>,
	reenrolling: Reenrolling,
) {
	let device = &relay.device;
	let Some(enrollment) = relay.ledger.enrollment() else {
		return;
	};
	let Some(profile_id) = relay.ledger.profile_id() else {
		return;
	};
	if device.signed_in_profile().as_deref() != Some(profile_id.as_str()) {
		return;
	}
	if relay.ledger.active_reenroll().is_none() {
		relay.ledger.begin_reenroll().ok();
	}
	let Some(token) = device.device_token().await else {
		try_again(relay, None);
		notice_failed_wake(device, reenrolling.trigger);
		return;
	};
	device.home().note_device_token(&token);
	let candidate = match reenrolling.candidate {
		Some(candidate) => candidate,
		None => {
			let Some(gated) = relay.gated() else {
				return;
			};
			match gated.keys().await {
				Ok(keys) => {
					relay.ledger.resume().ok();
					keys
				}
				Err(error) => {
					match failure(relay, error) {
						Ok(later) => {
							let asked_ms = later.retry_after.map(|asked| {
								i64::try_from(asked.as_millis())
									.unwrap_or(i64::MAX)
							});
							try_again(relay, asked_ms);
							notice_failed_wake(device, reenrolling.trigger);
						}
						Err(Failure::Paused) => {
							paused_by_the_server(relay);
							try_again(relay, None);
						}
						Err(_) => {}
					}
					return;
				}
			}
		}
	};
	device.home().cancelled.store(false, Ordering::SeqCst);
	let enrolled = enrolled(
		relay,
		Enrolling {
			profile_id: &profile_id,
			device_token: &token,
			candidate: &candidate,
		},
	)
	.await;
	match enrolled {
		Ok(()) => {
			if reenrolling.cause == Cause::Moved {
				relay.ledger.queue_unenroll(&enrollment.record()).ok();
			}
			device.home().set_run_due(None);
			wake_resolved(device);
		}
		Err(Failure::Later(asked_ms)) => {
			try_again(relay, asked_ms);
			notice_failed_wake(device, reenrolling.trigger);
		}
		Err(Failure::Refused(_)) => {
			try_again(relay, None);
			notice_failed_wake(device, reenrolling.trigger);
		}
		Err(Failure::Paused) => {
			paused_by_the_server(relay);
			try_again(relay, None);
		}
		Err(Failure::Stopped(_) | Failure::Cancelled) => {}
	}
}

fn notice_failed_wake<D: Device>(device: &D, trigger: CheckTrigger) {
	let Some(pause) = device.wake_notice() else {
		return;
	};
	if pause.shown || trigger != CheckTrigger::Scheduled {
		return;
	}
	device.show_wake_notice();
	device.save_wake_notice(Some(WakeNotice { shown: true }));
}

fn wake_resolved<D: Device>(device: &D) {
	if device.wake_notice().is_some() {
		device.save_wake_notice(None);
		device.withdraw_wake_notice();
	}
}

pub(super) async fn received<D: Device>(
	device: &D,
	record: Option<&str>,
) -> bool {
	let _held = device.hold().await;
	let Reach::Ready(relay) = reach(device) else {
		return false;
	};
	let ledger = relay.ledger;
	let opened = ledger.store().open_record(Arrival {
		record,
		committed_relay_key: ledger.relay_key(),
	});
	let Ok(Ok(Opened {
		slot,
		p256dh,
		message,
		signature_hex,
	})) = opened
	else {
		return false;
	};
	if ledger.stopping() {
		return false;
	}
	match (slot, message) {
		(KeySlot::Setup, RelayMessage::Proof { code, .. }) => ledger
			.store()
			.store_proof(Proof {
				p256dh: &p256dh,
				code: &code,
			})
			.unwrap_or(false),
		(
			KeySlot::Committed,
			RelayMessage::Resync {
				ts,
				fcm_token,
				relay_key,
			},
		) => {
			if ledger.relay_key().as_ref() != Some(&relay_key)
				|| ledger.seen_before(&signature_hex) != Ok(false)
			{
				return false;
			}
			resynced(relay, ts, &fcm_token).await
		}
		(KeySlot::Committed, RelayMessage::Reenroll { ts }) => {
			if !is_fresh(ts, device.now_seconds())
				|| ledger.seen_before(&signature_hex) != Ok(false)
			{
				return false;
			}
			woken(relay);
			true
		}
		(KeySlot::Setup | KeySlot::Committed, _) => false,
	}
}

async fn resynced<D: Device>(
	relay: &'static Relay<D>,
	ts: i64,
	fcm_token: &str,
) -> bool {
	let Some(instance) = relay.ledger.instance() else {
		return false;
	};
	if relay.ledger.accept_resync(&instance, ts, fcm_token) != Ok(true) {
		return false;
	}
	tokens_settled(relay).await;
	true
}

fn woken<D: Device>(relay: &Relay<D>) {
	let device = &relay.device;
	if device.wake_notice().is_none() {
		device.save_wake_notice(Some(WakeNotice { shown: false }));
	}
	relay.ledger.begin_reenroll().ok();
	let plan = ReenrollPlan::new(|| device.random_fraction());
	let due = device
		.now_seconds()
		.saturating_add(plan.first_try_delay_ms() / 1_000);
	device.home().set_run_due(Some(due));
	device.submit_refresh(due);
}

pub(super) async fn device_token_arrived<D: Device>(device: &D, token: &str) {
	if !device.home().note_device_token(token) {
		return;
	}
	let Reach::Ready(relay) = reach(device) else {
		return;
	};
	let moved = relay
		.ledger
		.enrollment()
		.is_some_and(|enrollment| enrollment.to.as_deref() != Some(token));
	if moved {
		maintain(device, CheckTrigger::AppOpened).await;
	}
}

pub(super) async fn released<D: Device>(
	device: &D,
	ended: Option<&str>,
	deadline: Instant,
) {
	let _held = device.hold().await;
	let _flow = tokio::time::timeout_at(
		deadline.min(Instant::now() + LOCK_WAIT),
		device.home().flow.lock(),
	)
	.await
	.ok();
	let Reach::Ready(relay) = reach(device) else {
		return;
	};
	device.home().cancel();
	let ledger = relay.ledger;
	let Some(owner) = ledger.profile_id() else {
		ledger.store().abandon_setup().ok();
		return;
	};
	let releasing = ended
		.map(str::to_owned)
		.or_else(|| device.signed_in_profile());
	if releasing
		.as_deref()
		.is_some_and(|profile_id| profile_id != owner)
	{
		return;
	}
	ledger.retire().ok();
	let registrar = relay.registrar;
	let holder = device.clone();
	let torn_down_profile = owner.clone();
	let torn_down = detached(&device.spawner(), async move {
		let _held = holder.hold().await;
		registrar.tear_down(&torn_down_profile).await
	});
	tokio::time::timeout_at(deadline, torn_down).await.ok();
	ledger.forget(None).ok();
	ledger.store().abandon_setup().ok();
	write_settings(relay);
	wake_resolved(device);
	device.clear_notifications();
	tokio::time::timeout_at(deadline, unenroll_queued(relay))
		.await
		.ok();
	ledger.drop_orphans(Some(&owner)).ok();
}

async fn unenroll_queued<D: Device>(relay: &Relay<D>) {
	let Some(gated) = relay.gated() else {
		return;
	};
	let mut unenrolls = Maintenance::new(relay.kill_switch).unenrolls();
	while let Some(record) = unenrolls.next_record() {
		let unenrolled = gated
			.unenroll(&Record {
				p256dh: record.p256dh.clone(),
				credential: record.credential.clone(),
			})
			.await;
		let answer = unenroll_answer(relay, unenrolled);
		unenrolls.answered(&record, answer);
		match answer {
			UnenrollAnswer::Unverified => {
				relay.ledger.bar_unenrolls().ok();
				return;
			}
			UnenrollAnswer::Outdated => return,
			UnenrollAnswer::Done
			| UnenrollAnswer::Gone
			| UnenrollAnswer::CredentialRejected
			| UnenrollAnswer::Refused
			| UnenrollAnswer::Retry => {}
		}
	}
}

fn unenroll_answer<D: Device>(
	relay: &Relay<D>,
	unenrolled: Result<(), Gated>,
) -> UnenrollAnswer {
	let error = match unenrolled {
		Ok(()) => return UnenrollAnswer::Done,
		Err(Gated::Refused) => return UnenrollAnswer::Retry,
		Err(Gated::Failed(error)) => error,
	};
	if let Some(stop) = error.stop() {
		relay.kill_switch.fire_on(stop);
	}
	match error {
		ServerError::Gone => UnenrollAnswer::Gone,
		ServerError::CredentialRejected => UnenrollAnswer::CredentialRejected,
		ServerError::Verification(_) => match error.stop() {
			Some(Stop::Outdated) => UnenrollAnswer::Outdated,
			Some(_) | None => UnenrollAnswer::Unverified,
		},
		ServerError::Request(_)
		| ServerError::DestinationRejected
		| ServerError::Conflict(_) => UnenrollAnswer::Refused,
		ServerError::Paused | ServerError::Transient(_) => {
			UnenrollAnswer::Retry
		}
	}
}

fn schedule_refresh<D: Device>(relay: &Relay<D>) {
	let device = &relay.device;
	let ledger = relay.ledger;
	let now = device.now_seconds();
	let soon = now.saturating_add(CHECK_SPACING_SECONDS);
	let run_due = ledger
		.active_reenroll()
		.and(device.home().run_due())
		.map(|due| due.max(now));
	let due = [
		run_due,
		ledger.stop_retry_due(),
		ledger.orphans_pending().then_some(now),
		(!ledger.orphaned_records().is_empty()).then_some(soon),
		registration_pending(relay).then_some(soon),
		ledger
			.paired()
			.then(|| now.saturating_add(CHECK_EVERY_SECONDS)),
	]
	.into_iter()
	.flatten()
	.min();
	if let Some(due) = due {
		device.submit_refresh(due);
	}
}

fn write_settings<D: Device>(relay: &Relay<D>) {
	let store = relay.ledger.store();
	let current = store.settings();
	let wanted = PushSettings {
		enabled: relay.device.choices().delivers() && relay.ledger.paired(),
		language: relay.device.language(),
		..current.clone()
	};
	if wanted != current {
		store.save_settings(&wanted);
	}
}

pub(super) fn choices<D: Device>(device: &D) -> Choices {
	device.choices()
}

pub(super) fn choose<D: Device>(device: &D, choices: Choices) {
	device.save_choices(choices);
	if let Reach::Ready(relay) = reach(device) {
		write_settings(relay);
	}
}

pub(super) fn categories<D: Device>(
	device: &D,
) -> Result<Vec<PushCategory>, PushError> {
	let relay = ready(device)?;
	let settings = relay.ledger.store().settings();
	Ok([(MESSAGES, settings.messages), (TAPS, settings.taps)]
		.into_iter()
		.map(|(category, enabled)| PushCategory {
			category: category.to_owned(),
			enabled,
			system_blocked: false,
		})
		.collect())
}

pub(super) fn set_category<D: Device>(
	device: &D,
	category: &str,
	enabled: bool,
) -> Result<(), PushError> {
	let relay = ready(device)?;
	let store = relay.ledger.store();
	let current = store.settings();
	let wanted = match category {
		MESSAGES => PushSettings {
			messages: enabled,
			..current
		},
		TAPS => PushSettings {
			taps: enabled,
			..current
		},
		_ => return Err(PushError::Failed),
	};
	store.save_settings(&wanted);
	Ok(())
}

pub(super) async fn refreshed<D: Device>(device: &D) -> bool {
	maintain(device, CheckTrigger::Scheduled).await;
	match reach(device) {
		Reach::Ready(relay) => {
			!relay.ledger.orphans_pending()
				&& !registration_pending(relay)
				&& !relay.kill_switch.unfinished()
		}
		Reach::NotApplicable => true,
		Reach::Unavailable => false,
	}
}

#[cfg(test)]
mod tests;

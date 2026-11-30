use std::collections::BTreeSet;
use std::future::Future;
use std::sync::atomic::AtomicI64;
use std::sync::{Mutex, OnceLock, PoisonError};

use push_client::ServerConfig;
use push_gate::PushServer;
use push_helper_link::{HelperLedger, NotOpened, SealedLink, SetupId};
use relay_protocol::{
	KillSwitch, Ledger, Registrar, Shutdown, Stop, StopRetry, Store,
	TokenRegistry, Unwritten, CHECK_SPACING_SECONDS,
};

use super::tokens::Spawner;
use super::HelperState;

pub(super) type HelperKillSwitch<S> = KillSwitch<'static, S, HelperShutdown>;

pub(super) type HelperRegistrar<S, R> =
	Registrar<'static, S, R, HelperKillSwitch<S>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LoadFailure {
	Unreadable,
	Undecodable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Notice {
	Stopped,
	Outdated,
	Damaged,
	Missing,
}

pub(super) trait Device: Clone + Send + Sync + 'static {
	type Store: Store + Send + Sync + 'static;
	type Registry: TokenRegistry + Send + Sync + 'static;
	type Server: PushServer + Send + Sync + 'static;
	type Spawner: Spawner;
	type Hold: Send + 'static;

	fn home(&self) -> &'static Home<Self>;

	fn applicable(&self) -> bool;

	fn open_store(&self) -> Option<Self::Store>;

	fn registry(&self) -> Self::Registry;

	fn server(&self) -> Option<Self::Server>;

	fn push_server(&self) -> ServerConfig<'static>;

	fn spawner(&self) -> Self::Spawner;

	fn kill_switch(
		&self,
		ledger: &'static Ledger<Self::Store>,
		shutdown: &'static HelperShutdown,
	) -> HelperKillSwitch<Self::Store>;

	fn hold(&self) -> impl Future<Output = Self::Hold> + Send;

	fn now_seconds(&self) -> i64;

	fn monotonic_ms(&self) -> i64;

	fn signed_in_profile(&self) -> Option<String>;

	fn load(&self, profile_id: &str) -> Result<HelperLedger, LoadFailure>;

	fn store(&self, profile_id: &str, ledger: &HelperLedger) -> bool;

	fn forget(&self, profile_id: &str) -> bool;

	fn helper_installed(&self) -> impl Future<Output = bool> + Send;

	fn open(
		&self,
		link: SealedLink,
	) -> impl Future<Output = Result<(), NotOpened>> + Send;

	fn notify(&self, notice: Notice);

	fn publish(&self, state: HelperState);

	fn kept_stop(&self) -> Option<Stop>;

	fn keep_stop(&self, stop: Option<Stop>);

	fn aborted_setup(&self) -> Option<SetupId>;

	fn mark_aborted_setup(&self, setup: Option<SetupId>);

	fn submit_refresh(&self, due_seconds: i64);

	fn tokens_dropped(&self, count: usize);

	fn records_dropped(&self, count: usize);
}

pub(super) struct HelperShutdown {
	abort: Box<dyn Fn() + Send + Sync>,
	prompt_deletion: OnceLock<Box<dyn Fn() + Send + Sync>>,
	orphan_cleanup: Box<dyn Fn() + Send + Sync>,
	stop_retry: Box<dyn Fn(StopRetry<Unwritten>) + Send + Sync>,
}

pub(super) fn registration_pending<S: Store>(ledger: &Ledger<S>) -> bool {
	ledger.registration_due() && ledger.broken().is_none()
}

pub(super) fn schedule_refresh<D: Device>(
	device: &D,
	ledger: &Ledger<D::Store>,
	stop_due: Option<i64>,
) {
	let now = device.now_seconds();
	let orphans_due = ledger.orphans_pending().then_some(now);
	let registration_due = registration_pending(ledger)
		.then(|| now.saturating_add(CHECK_SPACING_SECONDS));
	if let Some(due_seconds) = [
		stop_due,
		ledger.stop_retry_due(),
		orphans_due,
		registration_due,
	]
	.into_iter()
	.flatten()
	.min()
	{
		device.submit_refresh(due_seconds);
	}
}

impl Shutdown for HelperShutdown {
	type Failure = Unwritten;

	fn abort_setup(&self) -> Result<(), Unwritten> {
		(self.abort)();
		Ok(())
	}

	fn cancel_jobs(&self) -> Result<(), Unwritten> {
		Ok(())
	}

	fn unregister_distributor(&self, _instance: &str) -> Result<(), Unwritten> {
		Ok(())
	}

	fn schedule_orphan_cleanup(&self) -> Result<(), Unwritten> {
		(self.orphan_cleanup)();
		Ok(())
	}

	fn leave_relay(&self) -> Result<(), Unwritten> {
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

fn aborted<D: Device>(device: &D) {
	let Some(profile_id) = device.signed_in_profile() else {
		return;
	};
	let Ok(mut ledger) = device.load(&profile_id) else {
		return;
	};
	let Some(setup) = ledger.setup() else {
		return;
	};
	device.mark_aborted_setup(Some(setup));
	if ledger.abort_setup(setup) {
		device.store(&profile_id, &ledger);
	}
}

pub(super) struct Relay<D: Device> {
	pub(super) device: D,
	pub(super) ledger: &'static Ledger<D::Store>,
	pub(super) kill_switch: &'static HelperKillSwitch<D::Store>,
	pub(super) registrar: &'static HelperRegistrar<D::Store, D::Registry>,
	pub(super) server: Option<&'static D::Server>,
	pub(super) unenrolls_put_off_until: AtomicI64,
}

impl<D: Device> Relay<D> {
	fn open(device: &D) -> Option<&'static Relay<D>> {
		let store = device.open_store()?;
		let clock = device.clone();
		let tokens = device.clone();
		let records = device.clone();
		let ledger: &'static Ledger<D::Store> = Box::leak(Box::new(
			Ledger::new(store, move || clock.now_seconds())
				.on_tokens_dropped(move |count| tokens.tokens_dropped(count))
				.on_records_dropped(move |count| {
					records.records_dropped(count)
				}),
		));
		let keeper = device.clone();
		let cleaner = device.clone();
		let aborter = device.clone();
		let shutdown: &'static HelperShutdown =
			Box::leak(Box::new(HelperShutdown {
				abort: Box::new(move || aborted(&aborter)),
				prompt_deletion: OnceLock::new(),
				orphan_cleanup: Box::new(move || {
					schedule_refresh(&cleaner, ledger, None);
				}),
				stop_retry: Box::new(move |retry| {
					if let Some(stop) = retry.stop {
						keeper.keep_stop(Some(stop));
					}
					schedule_refresh(&keeper, ledger, Some(retry.due_seconds));
				}),
			}));
		let kill_switch: &'static HelperKillSwitch<D::Store> =
			Box::leak(Box::new(device.kill_switch(ledger, shutdown)));
		let registry: &'static D::Registry =
			Box::leak(Box::new(device.registry()));
		let registrar: &'static HelperRegistrar<D::Store, D::Registry> =
			Box::leak(Box::new(Registrar::new(ledger, registry, kill_switch)));
		let server =
			device.server().map(|server| &*Box::leak(Box::new(server)));
		let relay: &'static Relay<D> = Box::leak(Box::new(Relay {
			device: device.clone(),
			ledger,
			kill_switch,
			registrar,
			server,
			unenrolls_put_off_until: AtomicI64::new(i64::MIN),
		}));
		shutdown
			.prompt_deletion
			.set(Box::new(move || relay.delete_orphans_promptly()))
			.ok();
		Some(relay)
	}

	fn delete_orphans_promptly(&'static self) {
		self.device.spawner().spawn(async move {
			let _held = self.device.hold().await;
			let now_ms = || self.device.monotonic_ms();
			self.registrar.delete_orphans_promptly(&now_ms).await;
		});
	}
}

pub(super) struct Home<D: Device> {
	relay: Mutex<Option<&'static Relay<D>>>,
	pub(super) flow: tokio::sync::Mutex<()>,
	releasing: Mutex<BTreeSet<String>>,
}

pub(super) struct Releasing<'a> {
	releasing: &'a Mutex<BTreeSet<String>>,
}

impl Drop for Releasing<'_> {
	fn drop(&mut self) {
		self.releasing
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.clear();
	}
}

impl<D: Device> Home<D> {
	pub(super) const fn new() -> Home<D> {
		Home {
			relay: Mutex::new(None),
			flow: tokio::sync::Mutex::const_new(()),
			releasing: Mutex::new(BTreeSet::new()),
		}
	}

	pub(super) fn releasing(
		&self,
		profiles: &BTreeSet<String>,
	) -> Releasing<'_> {
		self.releasing
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.clone_from(profiles);
		Releasing {
			releasing: &self.releasing,
		}
	}

	pub(super) fn is_releasing(&self, profile_id: &str) -> bool {
		self.releasing
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.contains(profile_id)
	}

	pub(super) fn relay(&self, device: &D) -> Option<&'static Relay<D>> {
		let mut opened =
			self.relay.lock().unwrap_or_else(PoisonError::into_inner);
		if let Some(relay) = *opened {
			return Some(relay);
		}
		let relay = Relay::open(device)?;
		*opened = Some(relay);
		Some(relay)
	}
}

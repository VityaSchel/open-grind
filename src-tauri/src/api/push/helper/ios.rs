use std::any::Any;
use std::cell::{Cell, OnceCell};
use std::future::{pending, Future};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use block2::RcBlock;
use objc2::runtime::{AnyObject, Bool};
use objc2::MainThreadMarker;
use objc2_foundation::{NSDictionary, NSString, NSUserDefaults, NSURL};
use objc2_ui_kit::{
	UIApplication, UIApplicationState,
	UIApplicationWillEnterForegroundNotification,
};
use push_client::{PushClient, ServerConfig};
use push_helper_link::{
	HelperLedger, NotOpened, SealedLink, SetupId, HELPER_SCHEME,
};
use push_store::{GroupStore, Unavailable, Vault};
use relay_protocol::{KillSwitch, Ledger, Stop};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::sync::oneshot;

use super::app_store::{app_group, AppVault, NoPreferences};
use super::flow;
use super::relay::{
	Device, HelperKillSwitch, HelperShutdown, Home, LoadFailure, Notice,
	Releasing,
};
use super::rules::{is_helper_answer, opening, Attempt};
use super::tokens::{Account, GrindrCalls, GrindrRegistry, Spawner};
use super::{
	HelperState, HelperStatePayload, DAMAGED_EVENT, MISSING_EVENT,
	OUTDATED_EVENT, STATE_EVENT, STOPPED_EVENT,
};
use crate::api::push::delivery::{self, IosDelivery};
use crate::api::push::taps;
use crate::api::push::token_calls::TokenRequest;
use crate::background_task::{background_hold, BackgroundHold};
use crate::error::AppError;
use crate::push_server::PUSH_SERVER;
use crate::state::{self, AppState};
use crate::storage;
use crate::uikit::{observe, on_main_thread, Observer};

pub(in crate::api::push) mod refresh;

pub use refresh::register as register_refresh;

const LEDGER_ENTRY_PREFIX: &str = "push-helper.";
const KEPT_STOP_KEY: &str = "push-helper.stop-retry";
const SETUP_ABORTED_KEY: &str = "push-helper.setup-aborted";
const MAIN_THREAD_TAG: &str = "push-helper";

static HOME: Home<IosDevice> = Home::new();
static PUBLISHED: Mutex<Option<HelperState>> = Mutex::new(None);
static APP: OnceLock<AppHandle> = OnceLock::new();

thread_local! {
	static FOREGROUND: OnceCell<Observer> = const { OnceCell::new() };
}

#[derive(Clone)]
struct IosDevice {
	app: AppHandle,
}

#[derive(Clone, Copy)]
pub(in crate::api::push) struct TauriSpawner;

impl Spawner for TauriSpawner {
	fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) {
		tauri::async_runtime::spawn(task);
	}
}

struct AppKeychain;

impl Vault for AppKeychain {
	fn read(&self, account: &str) -> Result<Option<Vec<u8>>, Unavailable> {
		let entry = storage::entry(account).map_err(|_| Unavailable)?;
		match entry.get_secret() {
			Ok(secret) => Ok(Some(secret)),
			Err(keyring_core::Error::NoEntry) => Ok(None),
			Err(_) => Err(Unavailable),
		}
	}

	fn write(&self, account: &str, secret: &[u8]) -> Result<(), Unavailable> {
		storage::entry(account)
			.map_err(|_| Unavailable)?
			.set_secret(secret)
			.map_err(|_| Unavailable)
	}

	fn delete(&self, account: &str) -> Result<(), Unavailable> {
		let entry = storage::entry(account).map_err(|_| Unavailable)?;
		match entry.delete_credential() {
			Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
			Err(_) => Err(Unavailable),
		}
	}
}

#[derive(Clone, Copy)]
pub(in crate::api::push) struct SharedGrindr;

impl GrindrCalls for SharedGrindr {
	fn account(&self, profile_id: &str) -> Account {
		let Some(client) = state::shared() else {
			return Account::Unknown;
		};
		let sessions = client.session_receiver();
		let signed_in = sessions.borrow().as_ref().map(|session| {
			session.credentials.profile_id.clone().unwrap_or_default()
		});
		match signed_in {
			None => Account::SignedOut,
			Some(signed_in)
				if !profile_id.is_empty() && signed_in == profile_id =>
			{
				Account::Paired
			}
			Some(_) => Account::Changed,
		}
	}

	async fn left(&self, profile_id: &str) {
		let Some(client) = state::shared() else {
			return pending().await;
		};
		let left = client
			.session_receiver()
			.wait_for(|session| {
				session.as_ref().and_then(|session| {
					session.credentials.profile_id.as_deref()
				}) != Some(profile_id)
			})
			.await
			.is_ok();
		if !left {
			pending::<()>().await;
		}
	}

	async fn send(&self, request: TokenRequest) -> Option<u16> {
		let client = state::shared()?;
		let mut planned = client.request(request.method, &request.path);
		if let Some(body) = &request.body {
			planned = planned.json(body);
		}
		planned.send().await.ok().map(|response| response.status)
	}
}

impl Device for IosDevice {
	type Store = GroupStore<AppVault<AppKeychain>, NoPreferences>;
	type Registry = GrindrRegistry<SharedGrindr, TauriSpawner>;
	type Server = PushClient;
	type Spawner = TauriSpawner;
	type Hold = BackgroundHold<tauri::Wry>;

	fn home(&self) -> &'static Home<IosDevice> {
		&HOME
	}

	fn applicable(&self) -> bool {
		delivery::this_build() == Some(IosDelivery::Helper)
	}

	fn open_store(&self) -> Option<Self::Store> {
		let app_data = self.app.path().app_local_data_dir().ok()?;
		app_group(AppKeychain, &app_data).open_for_app().ok()
	}

	fn registry(&self) -> GrindrRegistry<SharedGrindr, TauriSpawner> {
		GrindrRegistry {
			calls: SharedGrindr,
			spawner: TauriSpawner,
		}
	}

	fn server(&self) -> Option<PushClient> {
		PushClient::new(&PUSH_SERVER).ok()
	}

	fn push_server(&self) -> ServerConfig<'static> {
		PUSH_SERVER
	}

	fn spawner(&self) -> TauriSpawner {
		TauriSpawner
	}

	fn kill_switch(
		&self,
		ledger: &'static Ledger<Self::Store>,
		shutdown: &'static HelperShutdown,
	) -> HelperKillSwitch<Self::Store> {
		KillSwitch::new(ledger, shutdown)
	}

	fn hold(&self) -> impl Future<Output = BackgroundHold<tauri::Wry>> + Send {
		background_hold(&self.app)
	}

	fn now_seconds(&self) -> i64 {
		SystemTime::now()
			.duration_since(UNIX_EPOCH)
			.map_or(0, |elapsed| {
				i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
			})
	}

	fn monotonic_ms(&self) -> i64 {
		static STARTED: OnceLock<Instant> = OnceLock::new();
		let elapsed = STARTED.get_or_init(Instant::now).elapsed();
		i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
	}

	fn signed_in_profile(&self) -> Option<String> {
		let state = self.app.try_state::<AppState>()?;
		let sessions = state.client().ok()?.session_receiver();
		let profile_id =
			sessions.borrow().as_ref()?.credentials.profile_id.clone();
		profile_id
	}

	fn load(&self, profile_id: &str) -> Result<HelperLedger, LoadFailure> {
		let entry = storage::entry(&entry_name(profile_id))
			.map_err(|_| LoadFailure::Unreadable)?;
		match entry.get_secret() {
			Ok(stored) => HelperLedger::from_stored(&stored)
				.map_err(|_| LoadFailure::Undecodable),
			Err(keyring_core::Error::NoEntry) => Ok(HelperLedger::new()),
			Err(_) => Err(LoadFailure::Unreadable),
		}
	}

	fn store(&self, profile_id: &str, ledger: &HelperLedger) -> bool {
		storage::entry(&entry_name(profile_id))
			.is_ok_and(|entry| entry.set_secret(&ledger.to_stored()).is_ok())
	}

	fn forget(&self, profile_id: &str) -> bool {
		storage::entry(&entry_name(profile_id)).is_ok_and(|entry| {
			matches!(
				entry.delete_credential(),
				Ok(()) | Err(keyring_core::Error::NoEntry)
			)
		})
	}

	fn helper_installed(&self) -> impl Future<Output = bool> + Send {
		let (sender, receiver) = oneshot::channel();
		on_main_thread(&self.app, MAIN_THREAD_TAG, move |mtm| {
			sender.send(helper_can_be_opened(mtm)).ok();
		});
		async move { receiver.await.unwrap_or(false) }
	}

	fn open(
		&self,
		link: SealedLink,
	) -> impl Future<Output = Result<(), NotOpened>> + Send {
		let (sender, receiver) = oneshot::channel();
		on_main_thread(&self.app, MAIN_THREAD_TAG, move |mtm| {
			open_url(mtm, link.as_str(), sender);
		});
		async move { receiver.await.unwrap_or(Err(NotOpened::NotInFront)) }
	}

	fn notify(&self, notice: Notice) {
		let event = match notice {
			Notice::Stopped => STOPPED_EVENT,
			Notice::Outdated => OUTDATED_EVENT,
			Notice::Damaged => DAMAGED_EVENT,
			Notice::Missing => MISSING_EVENT,
		};
		self.app.emit(event, ()).ok();
	}

	fn publish(&self, state: HelperState) {
		let mut published =
			PUBLISHED.lock().unwrap_or_else(PoisonError::into_inner);
		if *published != Some(state) {
			*published = Some(state);
			self.app
				.emit(STATE_EVENT, HelperStatePayload::from(state))
				.ok();
		}
	}

	fn kept_stop(&self) -> Option<Stop> {
		let kept = NSUserDefaults::standardUserDefaults()
			.stringForKey(&NSString::from_str(KEPT_STOP_KEY))?;
		Stop::of_wire(&kept.to_string())
	}

	fn keep_stop(&self, stop: Option<Stop>) {
		let defaults = NSUserDefaults::standardUserDefaults();
		let key = NSString::from_str(KEPT_STOP_KEY);
		match stop {
			Some(stop) => unsafe {
				defaults.setObject_forKey(
					Some(&NSString::from_str(stop.wire())),
					&key,
				);
			},
			None => defaults.removeObjectForKey(&key),
		}
	}

	fn aborted_setup(&self) -> Option<SetupId> {
		let aborted = NSUserDefaults::standardUserDefaults()
			.stringForKey(&NSString::from_str(SETUP_ABORTED_KEY))?;
		SetupId::of_wire(&aborted.to_string())
	}

	fn mark_aborted_setup(&self, setup: Option<SetupId>) {
		let defaults = NSUserDefaults::standardUserDefaults();
		let key = NSString::from_str(SETUP_ABORTED_KEY);
		match setup {
			Some(setup) => unsafe {
				defaults.setObject_forKey(
					Some(&NSString::from_str(&setup.wire())),
					&key,
				);
			},
			None => defaults.removeObjectForKey(&key),
		}
	}

	fn submit_refresh(&self, due_seconds: i64) {
		refresh::submit(due_seconds);
	}

	fn tokens_dropped(&self, count: usize) {
		tracing::warn!(
			"[push-helper] dropped {count} Grindr tokens it could not delete"
		);
	}

	fn records_dropped(&self, count: usize) {
		tracing::warn!(
			"[push-helper] dropped {count} unenrolls it could not keep"
		);
	}
}

pub fn install(app: &AppHandle) {
	APP.set(app.clone()).ok();
	let opened = app.clone();
	tao::platform::ios::set_open_url_handler(move |url| {
		let device = IosDevice {
			app: opened.clone(),
		};
		if is_helper_answer(url) {
			let url = url.to_owned();
			tauri::async_runtime::spawn(async move {
				flow::receive(&device, &url).await;
			});
		} else if let Some(deeplink) = flow::tapped(&device, url) {
			taps::leave(deeplink);
		}
	});
	let foregrounded = app.clone();
	on_main_thread(app, MAIN_THREAD_TAG, move |_| {
		FOREGROUND.with(|observer| {
			observer.get_or_init(|| unsafe {
				observe(
					UIApplicationWillEnterForegroundNotification,
					move |_, _| {
						let device = IosDevice {
							app: foregrounded.clone(),
						};
						tauri::async_runtime::spawn(async move {
							flow::foregrounded(&device).await;
						});
					},
				)
			});
		});
	});
	let device = IosDevice { app: app.clone() };
	tauri::async_runtime::spawn(async move {
		flow::launched(&device).await;
	});
}

#[must_use = "dropping this ends the release before the session is forgotten"]
pub struct AccountRelease {
	_releasing: Option<Releasing<'static>>,
}

pub async fn release_account<R: Runtime>(
	app: &AppHandle<R>,
	ended: Option<&str>,
	deadline: tokio::time::Instant,
) -> AccountRelease {
	let app = (app as &dyn Any).downcast_ref::<AppHandle>().cloned();
	debug_assert!(app.is_some(), "the release needs the app's own runtime");
	AccountRelease {
		_releasing: match app {
			Some(app) => {
				flow::released(&IosDevice { app }, ended, deadline).await
			}
			None => None,
		},
	}
}

pub async fn state(app: &AppHandle) -> HelperState {
	flow::state(&IosDevice { app: app.clone() }).await
}

pub async fn turn_on(app: &AppHandle) -> Result<HelperState, AppError> {
	flow::turn_on(&IosDevice { app: app.clone() }).await
}

pub async fn cancel(app: &AppHandle) -> Result<HelperState, AppError> {
	flow::cancel(&IosDevice { app: app.clone() }).await
}

pub async fn turn_off(app: &AppHandle) -> Result<HelperState, AppError> {
	flow::turn_off(&IosDevice { app: app.clone() }).await
}

pub(in crate::api::push) async fn refreshed() -> Option<bool> {
	let app = APP.get()?.clone();
	Some(flow::refreshed(&IosDevice { app }).await)
}

fn entry_name(profile_id: &str) -> String {
	format!("{LEDGER_ENTRY_PREFIX}{profile_id}")
}

fn helper_can_be_opened(mtm: MainThreadMarker) -> bool {
	let url = format!("{HELPER_SCHEME}://");
	NSURL::URLWithString(&NSString::from_str(&url)).is_some_and(|url| {
		UIApplication::sharedApplication(mtm).canOpenURL(&url)
	})
}

fn open_url(
	mtm: MainThreadMarker,
	url: &str,
	sender: oneshot::Sender<Result<(), NotOpened>>,
) {
	let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) else {
		sender.send(Err(NotOpened::Declined)).ok();
		return;
	};
	let application = UIApplication::sharedApplication(mtm);
	let in_front = application.applicationState() == UIApplicationState::Active;
	let pending = Cell::new(Some(sender));
	let completion = RcBlock::new(move |opened: Bool| {
		if let Some(sender) = pending.take() {
			let attempt = Attempt {
				opened: opened.as_bool(),
				in_front,
				installed: MainThreadMarker::new()
					.is_none_or(helper_can_be_opened),
			};
			sender.send(opening(attempt)).ok();
		}
	});
	let options = NSDictionary::<NSString, AnyObject>::new();
	unsafe {
		application.openURL_options_completionHandler(
			&url,
			&options,
			Some(&completion),
		);
	}
}

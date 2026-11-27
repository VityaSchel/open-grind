use std::cell::{Cell, OnceCell};
use std::sync::{Mutex as StateMutex, OnceLock, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use block2::RcBlock;
use objc2::runtime::{AnyObject, Bool};
use objc2::MainThreadMarker;
use objc2_foundation::{NSBundle, NSDictionary, NSString, NSURL};
use objc2_ui_kit::{
	UIApplication, UIApplicationWillEnterForegroundNotification,
};
use push_client::{Anchors, Lookup, PushClient, ServerConfig};
use push_helper_link::{
	CustomServer, Effect, HelperLedger, HelperServer, SealedLink, TokenChange,
	HELPER_SCHEME,
};
use push_store::{GroupStore, Keychain, Suite};
use relay_protocol::{Enrollment, Ledger, RelayKey};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{oneshot, Mutex};

use super::rules::{
	helper_record, is_helper_answer, is_self_signed, lookup_answer, state_of,
	Availability,
};
use super::{
	HelperState, HelperStatePayload, OUTDATED_EVENT, STATE_EVENT, STOPPED_EVENT,
};
use crate::api::push::PushError;
use crate::error::AppError;
use crate::push_server::PUSH_SERVER;
use crate::state::AppState;
use crate::storage;
use crate::uikit::{observe, on_main_thread, Observer};

type RelayLedger = Ledger<GroupStore<Keychain, Suite>>;

const LEDGER_ENTRY_PREFIX: &str = "push-helper.";
const MAIN_THREAD_TAG: &str = "push-helper";

static FLOW: Mutex<()> = Mutex::const_new(());
static PUBLISHED: StateMutex<Option<HelperState>> = StateMutex::new(None);

thread_local! {
	static FOREGROUND: OnceCell<Observer> = const { OnceCell::new() };
}

enum Reach {
	NotApplicable,
	Unavailable,
	Ready(RelayLedger),
}

trait GrindrTokens {
	async fn apply(&self, change: TokenChange);
}

struct NoOpUntilRelayExtension;

impl GrindrTokens for NoOpUntilRelayExtension {
	async fn apply(&self, _change: TokenChange) {}
}

pub fn install(app: &AppHandle) {
	let opened = app.clone();
	tao::platform::ios::set_open_url_handler(move |url| {
		if is_helper_answer(url) {
			tauri::async_runtime::spawn(receive(
				opened.clone(),
				url.to_owned(),
			));
		}
	});
	let foregrounded = app.clone();
	on_main_thread(app, MAIN_THREAD_TAG, move |_| {
		FOREGROUND.with(|observer| {
			observer.get_or_init(|| unsafe {
				observe(
					UIApplicationWillEnterForegroundNotification,
					move |_, _| {
						tauri::async_runtime::spawn(foreground(
							foregrounded.clone(),
						));
					},
				)
			});
		});
	});
	tauri::async_runtime::spawn(foreground(app.clone()));
}

pub async fn state(app: &AppHandle) -> HelperState {
	let _flow = FLOW.lock().await;
	settled(app).await
}

pub async fn turn_on(app: &AppHandle) -> Result<HelperState, AppError> {
	let _flow = FLOW.lock().await;
	let Reach::Ready(relay) = reach() else {
		return Ok(settled(app).await);
	};
	if !helper_installed(app).await {
		return Ok(settled(app).await);
	}
	let server = helper_server(&PUSH_SERVER).ok_or_else(failed)?;
	let profile_id = signed_in_profile(app).ok_or(AppError::NotSignedIn)?;
	let mut ledger = load(&profile_id).ok_or_else(failed)?;
	let effects = ledger.turn_on(server, None, &relay).map_err(|_| failed())?;
	store(&profile_id, &ledger)?;
	if !execute(app, effects).await {
		ledger.cancel();
		store(&profile_id, &ledger)?;
	}
	Ok(settled(app).await)
}

pub async fn cancel(app: &AppHandle) -> Result<HelperState, AppError> {
	let _flow = FLOW.lock().await;
	let Reach::Ready(_) = reach() else {
		return Ok(settled(app).await);
	};
	let profile_id = signed_in_profile(app).ok_or(AppError::NotSignedIn)?;
	let mut ledger = load(&profile_id).ok_or_else(failed)?;
	ledger.cancel();
	store(&profile_id, &ledger)?;
	Ok(settled(app).await)
}

pub async fn turn_off(app: &AppHandle) -> Result<HelperState, AppError> {
	let _flow = FLOW.lock().await;
	let Reach::Ready(relay) = reach() else {
		return Ok(settled(app).await);
	};
	let profile_id = signed_in_profile(app).ok_or(AppError::NotSignedIn)?;
	let mut ledger = load(&profile_id).ok_or_else(failed)?;
	let effects = ledger.turn_off(&relay).map_err(|_| failed())?;
	store(&profile_id, &ledger)?;
	execute(app, effects).await;
	Ok(settled(app).await)
}

async fn receive(app: AppHandle, url: String) {
	let _flow = FLOW.lock().await;
	let (Reach::Ready(relay), Some(profile_id)) =
		(reach(), signed_in_profile(&app))
	else {
		return;
	};
	let Some(mut ledger) = load(&profile_id) else {
		return;
	};
	let Ok(effects) = ledger.receive(&url, &relay, &profile_id, unix_now())
	else {
		return;
	};
	if store(&profile_id, &ledger).is_err() {
		return;
	}
	execute(&app, effects).await;
	settled(&app).await;
}

async fn foreground(app: AppHandle) {
	let _flow = FLOW.lock().await;
	if let (Reach::Ready(relay), Some(profile_id)) =
		(reach(), signed_in_profile(&app))
	{
		look_up(&app, &relay, &profile_id).await;
	}
	settled(&app).await;
}

async fn look_up(app: &AppHandle, relay: &RelayLedger, profile_id: &str) {
	let Some(mut ledger) = load(profile_id) else {
		return;
	};
	let (Some(record), Some(client)) = (
		ledger.lookup_due(relay, unix_now()).and_then(helper_record),
		push_client(),
	) else {
		return;
	};
	let answer = lookup_answer(
		client
			.lookup(Lookup {
				record: &record,
				app: None,
			})
			.await
			.outcome,
	);
	let Ok(effects) =
		ledger.after_lookup(answer, relay, profile_id, unix_now())
	else {
		return;
	};
	if store(profile_id, &ledger).is_err() {
		return;
	}
	execute(app, effects).await;
}

async fn execute(app: &AppHandle, effects: Vec<Effect>) -> bool {
	let mut every_link_opened = true;
	for effect in effects {
		match effect {
			Effect::GrindrToken(change) => {
				NoOpUntilRelayExtension.apply(change).await;
			}
			Effect::Unenroll(enrollment) => unenroll(enrollment).await,
			Effect::Open(link) => {
				let opened = open(app, link).await;
				every_link_opened &= opened;
			}
			Effect::StoppedNotice => {
				app.emit(STOPPED_EVENT, ()).ok();
			}
			Effect::OutdatedNotice => {
				app.emit(OUTDATED_EVENT, ()).ok();
			}
		}
	}
	every_link_opened
}

async fn unenroll(enrollment: Enrollment) {
	if let (Some(record), Some(client)) =
		(helper_record(enrollment), push_client())
	{
		client.unenroll(&record).await.ok();
	}
}

async fn settled(app: &AppHandle) -> HelperState {
	let availability = match reach() {
		Reach::NotApplicable => Availability::NotApplicable,
		Reach::Unavailable => Availability::Unavailable,
		Reach::Ready(_) => {
			let ledger = match signed_in_profile(app) {
				Some(profile_id) => load(&profile_id),
				None => Some(HelperLedger::new()),
			};
			match ledger {
				Some(ledger) => Availability::Available {
					installed: helper_installed(app).await,
					view: ledger.view(),
				},
				None => Availability::Unavailable,
			}
		}
	};
	let state = state_of(availability);
	publish(app, state);
	state
}

fn publish(app: &AppHandle, state: HelperState) {
	let mut published =
		PUBLISHED.lock().unwrap_or_else(PoisonError::into_inner);
	if *published != Some(state) {
		*published = Some(state);
		app.emit(STATE_EVENT, HelperStatePayload::from(state)).ok();
	}
}

fn reach() -> Reach {
	if cfg!(demo) || !is_self_signed(bundle_identifier().as_deref()) {
		return Reach::NotApplicable;
	}
	match push_store::shared_group().map(|group| group.open_for_app()) {
		Some(Ok(store)) => Reach::Ready(Ledger::new(store, unix_now)),
		Some(Err(_)) | None => Reach::Unavailable,
	}
}

fn bundle_identifier() -> Option<String> {
	NSBundle::mainBundle()
		.bundleIdentifier()
		.map(|identifier| identifier.to_string())
}

fn signed_in_profile(app: &AppHandle) -> Option<String> {
	let state = app.try_state::<AppState>()?;
	let sessions = state.client().ok()?.session_receiver();
	let profile_id = sessions.borrow().as_ref()?.credentials.profile_id.clone();
	profile_id
}

fn entry_name(profile_id: &str) -> String {
	format!("{LEDGER_ENTRY_PREFIX}{profile_id}")
}

fn load(profile_id: &str) -> Option<HelperLedger> {
	let entry = storage::entry(&entry_name(profile_id)).ok()?;
	match entry.get_secret() {
		Ok(stored) => {
			Some(HelperLedger::from_stored(&stored).unwrap_or_default())
		}
		Err(keyring_core::Error::NoEntry) => Some(HelperLedger::new()),
		Err(_) => None,
	}
}

fn store(profile_id: &str, ledger: &HelperLedger) -> Result<(), AppError> {
	storage::entry(&entry_name(profile_id))
		.map_err(|_| failed())?
		.set_secret(&ledger.to_stored())
		.map_err(|_| failed())
}

fn failed() -> AppError {
	AppError::Push(PushError::Failed)
}

fn helper_server(server: &ServerConfig<'_>) -> Option<HelperServer> {
	match server.anchors {
		Anchors::Official(_) => Some(HelperServer::Official),
		Anchors::Custom(custom) => {
			let relay_key = RelayKey::from_hex(custom.relay_key)?;
			let vapid_key = URL_SAFE_NO_PAD.decode(custom.vapid_key).ok()?;
			CustomServer::new(server.url, relay_key, &vapid_key)
				.ok()
				.map(HelperServer::Custom)
		}
	}
}

fn push_client() -> Option<&'static PushClient> {
	static CLIENT: OnceLock<Option<PushClient>> = OnceLock::new();
	CLIENT
		.get_or_init(|| PushClient::new(&PUSH_SERVER).ok())
		.as_ref()
}

fn unix_now() -> i64 {
	SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.map_or(0, |elapsed| {
			i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
		})
}

async fn helper_installed(app: &AppHandle) -> bool {
	let (sender, receiver) = oneshot::channel();
	on_main_thread(app, MAIN_THREAD_TAG, move |mtm| {
		sender
			.send(can_open(mtm, &format!("{HELPER_SCHEME}://")))
			.ok();
	});
	receiver.await.unwrap_or(false)
}

fn can_open(mtm: MainThreadMarker, url: &str) -> bool {
	NSURL::URLWithString(&NSString::from_str(url)).is_some_and(|url| {
		UIApplication::sharedApplication(mtm).canOpenURL(&url)
	})
}

async fn open(app: &AppHandle, link: SealedLink) -> bool {
	let (sender, receiver) = oneshot::channel();
	on_main_thread(app, MAIN_THREAD_TAG, move |mtm| {
		open_url(mtm, link.as_str(), sender);
	});
	receiver.await.unwrap_or(false)
}

fn open_url(mtm: MainThreadMarker, url: &str, sender: oneshot::Sender<bool>) {
	let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) else {
		sender.send(false).ok();
		return;
	};
	let pending = Cell::new(Some(sender));
	let completion = RcBlock::new(move |opened: Bool| {
		if let Some(sender) = pending.take() {
			sender.send(opened.as_bool()).ok();
		}
	});
	let options = NSDictionary::<NSString, AnyObject>::new();
	unsafe {
		UIApplication::sharedApplication(mtm)
			.openURL_options_completionHandler(
				&url,
				&options,
				Some(&completion),
			);
	}
}

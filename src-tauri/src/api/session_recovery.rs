use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::error::{AppError, BanInfo};
use crate::state::AppState;

const COALESCE: Duration = Duration::from_millis(1500);

const ATTEMPT_DELAYS: [Duration; 3] = [
	Duration::ZERO,
	Duration::from_secs(4),
	Duration::from_secs(12),
];

const REFRESH_BUFFER_SECS: u64 = 60;

const DEPRECATED_CLIENT_VERSION: i32 = 8;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionErrorPayload {
	pub message: String,
	pub unauthorized: bool,
	pub kind: String,
	pub attempts: u32,
	pub transient: bool,
	pub profile_id: Option<u64>,
}

pub struct SessionRecovery {
	running: AtomicBool,
	pub foreground: AtomicBool,
}

impl Default for SessionRecovery {
	fn default() -> Self {
		Self {
			running: AtomicBool::new(false),
			foreground: AtomicBool::new(true),
		}
	}
}

fn now_unix() -> u64 {
	SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.map(|d| d.as_secs())
		.unwrap_or(0)
}

pub(crate) fn profile_id_of(session: &grindr::Session) -> Option<u64> {
	session
		.credentials
		.profile_id
		.as_ref()
		.and_then(|id| id.parse().ok())
}

fn session_of(session: Option<&grindr::Session>) -> CurrentSession {
	match session {
		Some(session) => {
			let expires_at =
				session.token.as_ref().map(|token| token.expires_at);
			CurrentSession {
				profile_id: profile_id_of(session),
				expires_at,
				stale: expires_at
					.is_none_or(|at| at < now_unix() + REFRESH_BUFFER_SECS),
			}
		}
		None => CurrentSession::default(),
	}
}

fn still_stale(client: &grindr::GrindrClient) -> bool {
	session_of(client.session_receiver().borrow().as_ref()).stale
}

pub(crate) fn another_account_signed_in(
	session: Option<&grindr::Session>,
	profile_id: Option<u64>,
) -> bool {
	session.is_some_and(|session| profile_id_of(session) != profile_id)
}

pub fn report_refresh_failure<R: Runtime>(
	app: &AppHandle<R>,
	message: String,
	transient: bool,
	profile_id: Option<u64>,
) {
	let Ok(client) = app.state::<AppState>().client().cloned() else {
		return;
	};

	if !transient {
		let report = Report {
			profile_id,
			outcome: Outcome::Failed(SessionErrorPayload {
				message,
				unauthorized: false,
				kind: "Auth".to_owned(),
				attempts: 0,
				transient: false,
				profile_id,
			}),
		};
		let current = client.session_receiver().borrow().clone();
		deliver(app, report, current.as_ref());
		return;
	}

	if app
		.state::<SessionRecovery>()
		.running
		.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
		.is_err()
	{
		return;
	}

	let app = app.clone();
	tauri::async_runtime::spawn(async move {
		let report = supervise(
			|| client.is_active() && still_stale(&client),
			|| {
				client
					.session_receiver()
					.borrow()
					.as_ref()
					.and_then(profile_id_of)
			},
			|| async {
				client
					.refresh_session()
					.await
					.map(drop)
					.map_err(|e| AppError::from_client_error(e, &client))
			},
		)
		.await;
		app.state::<SessionRecovery>()
			.running
			.store(false, Ordering::SeqCst);
		let current = client.session_receiver().borrow().clone();
		deliver(&app, report, current.as_ref());
	});
}

struct Report {
	profile_id: Option<u64>,
	outcome: Outcome,
}

enum Outcome {
	Quiet,
	Failed(SessionErrorPayload),
	Banned(BanInfo),
	UnsupportedVersion(AppError),
}

fn deliver<R: Runtime>(
	app: &AppHandle<R>,
	report: Report,
	current: Option<&grindr::Session>,
) {
	let replaced = another_account_signed_in(current, report.profile_id);
	match report.outcome {
		Outcome::Failed(payload) if !replaced => {
			app.emit("auth:session-error", payload).ok();
		}
		Outcome::Banned(info) if !replaced => {
			app.emit("auth:banned", info).ok();
		}
		Outcome::UnsupportedVersion(error) => {
			app.emit("auth:unsupported-version", &error).ok();
		}
		_ => {}
	}
}

fn settled_by(
	error: AppError,
	attempts: u32,
	profile_id: Option<u64>,
) -> Result<Outcome, AppError> {
	match error {
		AppError::Banned(info) => Ok(Outcome::Banned(info)),
		refused @ AppError::Api {
			code: DEPRECATED_CLIENT_VERSION,
			..
		} => Ok(Outcome::UnsupportedVersion(refused)),
		AppError::Unauthorized { .. } | AppError::NotSignedIn => {
			Ok(Outcome::Failed(SessionErrorPayload {
				message: error.to_string(),
				unauthorized: true,
				kind: error.kind().to_owned(),
				attempts,
				transient: false,
				profile_id,
			}))
		}
		other => Err(other),
	}
}

async fn supervise<Refreshed>(
	owed: impl Fn() -> bool,
	signed_in: impl Fn() -> Option<u64>,
	refresh: impl Fn() -> Refreshed,
) -> Report
where
	Refreshed: Future<Output = Result<(), AppError>>,
{
	tokio::time::sleep(COALESCE).await;

	let mut attempts = 0;
	let mut last: Option<AppError> = None;
	let mut profile_id = None;

	for delay in ATTEMPT_DELAYS {
		tokio::time::sleep(delay).await;

		if !owed() {
			return Report {
				profile_id,
				outcome: Outcome::Quiet,
			};
		}

		attempts += 1;
		profile_id = signed_in();
		let outcome = match refresh().await {
			Ok(()) => Ok(Outcome::Quiet),
			Err(error) => settled_by(error, attempts, profile_id),
		};
		match outcome {
			Ok(outcome) => {
				return Report {
					profile_id,
					outcome,
				}
			}
			Err(retryable) => last = Some(retryable),
		}
	}

	let outcome = match last {
		Some(error) => Outcome::Failed(SessionErrorPayload {
			message: error.to_string(),
			unauthorized: false,
			kind: error.kind().to_owned(),
			attempts,
			transient: true,
			profile_id,
		}),
		None => Outcome::Quiet,
	};
	Report {
		profile_id,
		outcome,
	}
}

#[tauri::command]
pub async fn set_app_active(
	state: tauri::State<'_, AppState>,
	recovery: tauri::State<'_, SessionRecovery>,
	active: bool,
) -> Result<(), AppError> {
	recovery.foreground.store(active, Ordering::SeqCst);
	let client = state.client()?;
	let resuming = active && !client.is_active();
	client.set_active(active);
	if resuming {
		client.reset_transport().await?;
	}
	Ok(())
}

#[cfg(target_os = "ios")]
#[tauri::command]
pub async fn allow_suspension(
	app: AppHandle,
	state: tauri::State<'_, AppState>,
) -> Result<(), AppError> {
	if let Ok(client) = state.client() {
		if !client.is_active() {
			crate::api::ws::wait_until_disconnected(
				&mut client.connection_state(),
			)
			.await;
		}
	}
	crate::background_task::deactivated(&app);
	Ok(())
}

#[tauri::command]
pub async fn current_session(
	state: tauri::State<'_, AppState>,
) -> Result<CurrentSession, AppError> {
	let Ok(client) = state.client() else {
		return Ok(CurrentSession::default());
	};
	let session = session_of(client.session_receiver().borrow().as_ref());
	Ok(session)
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentSession {
	pub profile_id: Option<u64>,
	pub expires_at: Option<u64>,
	pub stale: bool,
}

#[cfg(test)]
mod tests {
	use std::sync::{Arc, Mutex};

	use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
	use tauri::Listener;
	use tokio::sync::watch;

	use super::*;

	fn session_expiring_at(expires_at: u64) -> grindr::Session {
		grindr::Session {
			credentials: grindr::Credentials {
				email: "a@b.c".to_owned(),
				profile_id: Some("42".to_owned()),
				auth_token: "tok".to_owned(),
				kind: grindr::SessionKind::Email,
				third_party_user_id: None,
			},
			token: Some(grindr::SessionToken {
				session_id: "sid".to_owned(),
				expires_at,
				restriction: None,
			}),
		}
	}

	fn session_awaiting_its_first_token() -> grindr::Session {
		let mut session = session_expiring_at(0);
		session.token = None;
		session
	}

	#[test]
	fn a_session_inside_the_refresh_buffer_reads_as_stale() {
		let fresh = session_of(Some(&session_expiring_at(now_unix() + 3600)));
		assert_eq!(fresh.profile_id, Some(42));
		assert!(!fresh.stale);

		let expiring = session_of(Some(&session_expiring_at(now_unix() + 30)));
		assert!(expiring.stale, "inside the 60s buffer counts as stale");

		assert!(session_of(Some(&session_expiring_at(0))).stale);

		let resumed = session_of(Some(&session_awaiting_its_first_token()));
		assert_eq!(resumed.profile_id, Some(42));
		assert!(resumed.stale, "no token yet means a refresh is owed");
		assert!(resumed.expires_at.is_none());
	}

	#[test]
	fn no_session_has_no_profile_and_owes_no_refresh() {
		let session = session_of(None);
		assert!(session.profile_id.is_none());
		assert!(!session.stale, "a signed-out app owes no refresh");
		assert!(session.expires_at.is_none());
	}

	#[test]
	fn an_unparseable_profile_id_reads_as_signed_out() {
		let mut stored = session_expiring_at(now_unix() + 3600);
		stored.credentials.profile_id = Some("not-a-number".to_owned());
		assert!(session_of(Some(&stored)).profile_id.is_none());
	}

	#[test]
	fn the_session_serializes_in_the_shape_the_frontend_parses() {
		let json =
			serde_json::to_value(session_of(Some(&session_expiring_at(42))))
				.unwrap();
		assert_eq!(json["profileId"], 42);
		assert_eq!(json["expiresAt"], 42);
		assert_eq!(json["stale"], true);

		let signed_out = serde_json::to_value(session_of(None)).unwrap();
		assert!(signed_out["profileId"].is_null());
	}

	#[test]
	fn a_refused_app_version_stops_the_retries_and_asks_for_an_update() {
		let outcome = settled_by(
			AppError::Api {
				code: 8,
				message: "The client version is deprecated".to_owned(),
			},
			1,
			Some(42),
		);

		let Ok(Outcome::UnsupportedVersion(error)) = outcome else {
			panic!("a refused app version must not be retried");
		};
		let json = serde_json::to_value(error).unwrap();
		assert_eq!(json["kind"], "Api");
		assert_eq!(json["message"]["code"], 8);
		assert_eq!(
			json["message"]["message"],
			"The client version is deprecated"
		);
	}

	#[test]
	fn other_api_errors_are_retried() {
		assert!(settled_by(
			AppError::Api {
				code: 500,
				message: "internal".to_owned(),
			},
			1,
			Some(42),
		)
		.is_err());
	}

	#[test]
	fn the_error_payload_serializes_in_the_shape_the_frontend_parses() {
		let json = serde_json::to_value(SessionErrorPayload {
			message: "connection reset".to_owned(),
			unauthorized: false,
			kind: "Http".to_owned(),
			attempts: 3,
			transient: true,
			profile_id: Some(42),
		})
		.unwrap();
		assert_eq!(json["message"], "connection reset");
		assert_eq!(json["unauthorized"], false);
		assert_eq!(json["kind"], "Http");
		assert_eq!(json["attempts"], 3);
		assert_eq!(json["transient"], true);
		assert_eq!(json["profileId"], 42);
	}

	fn signed_in_as(profile_id: &str) -> Option<grindr::Session> {
		let mut session = session_awaiting_its_first_token();
		session.credentials.profile_id = Some(profile_id.to_owned());
		Some(session)
	}

	fn unauthorized() -> AppError {
		AppError::Unauthorized {
			code: 401,
			message: "revoked".to_owned(),
		}
	}

	type Reported = Arc<Mutex<Vec<(String, serde_json::Value)>>>;

	fn reported(app: &tauri::App<MockRuntime>) -> Reported {
		let reported = Reported::default();
		for event in ["auth:session-error", "auth:banned"] {
			let reported = reported.clone();
			app.listen(event, move |emitted| {
				reported.lock().unwrap().push((
					event.to_owned(),
					serde_json::from_str(emitted.payload()).unwrap(),
				));
			});
		}
		reported
	}

	async fn supervised_while(
		sessions: &watch::Sender<Option<grindr::Session>>,
		next: Option<grindr::Session>,
		failure: impl Fn() -> AppError,
	) -> Report {
		let current = sessions.subscribe();
		supervise(
			|| true,
			|| current.borrow().as_ref().and_then(profile_id_of),
			|| {
				sessions.send_replace(next.clone());
				let failed = failure();
				async { Err(failed) }
			},
		)
		.await
	}

	fn delivered(
		sessions: &watch::Sender<Option<grindr::Session>>,
		report: Report,
	) -> Reported {
		let app = mock_builder().build(mock_context(noop_assets())).unwrap();
		let reported = reported(&app);
		deliver(app.handle(), report, sessions.borrow().as_ref());
		reported
	}

	#[tokio::test(start_paused = true)]
	async fn a_refusal_for_one_account_reports_nothing_once_another_signed_in()
	{
		let (sessions, _) = watch::channel(signed_in_as("101"));

		let report =
			supervised_while(&sessions, signed_in_as("202"), unauthorized)
				.await;

		assert_eq!(report.profile_id, Some(101));
		assert!(delivered(&sessions, report).lock().unwrap().is_empty());
	}

	#[tokio::test(start_paused = true)]
	async fn a_ban_for_one_account_reports_nothing_once_another_signed_in() {
		let (sessions, _) = watch::channel(signed_in_as("101"));

		let report = supervised_while(&sessions, signed_in_as("202"), || {
			AppError::Banned(BanInfo {
				kind: "profile".to_owned(),
				code: 27,
				message: "banned".to_owned(),
				reason: None,
				sub_reason: None,
				automated: None,
			})
		})
		.await;

		assert!(delivered(&sessions, report).lock().unwrap().is_empty());
	}

	#[tokio::test(start_paused = true)]
	async fn an_accounts_own_refusal_still_reports_it_as_unauthorized() {
		let (sessions, _) = watch::channel(signed_in_as("202"));

		let report =
			supervised_while(&sessions, signed_in_as("202"), unauthorized)
				.await;

		let events = delivered(&sessions, report).lock().unwrap().clone();
		assert_eq!(events.len(), 1);
		let (event, payload) = &events[0];
		assert_eq!(event, "auth:session-error");
		assert_eq!(payload["unauthorized"], true);
		assert_eq!(payload["profileId"], 202);
	}

	#[tokio::test(start_paused = true)]
	async fn a_refusal_after_the_session_ended_still_reports_it() {
		let (sessions, _) = watch::channel(signed_in_as("101"));

		let report = supervised_while(&sessions, None, unauthorized).await;

		let events = delivered(&sessions, report).lock().unwrap().clone();
		assert_eq!(events.len(), 1);
		assert_eq!(events[0].1["unauthorized"], true);
		assert_eq!(events[0].1["profileId"], 101);
	}

	#[tokio::test(start_paused = true)]
	async fn a_refused_app_version_is_reported_whoever_is_signed_in() {
		let (sessions, _) = watch::channel(signed_in_as("101"));

		let report = supervised_while(&sessions, signed_in_as("202"), || {
			AppError::Api {
				code: 8,
				message: "The client version is deprecated".to_owned(),
			}
		})
		.await;

		assert!(matches!(report.outcome, Outcome::UnsupportedVersion(_)));
		let app = mock_builder().build(mock_context(noop_assets())).unwrap();
		let refused = Arc::new(Mutex::new(false));
		let seen = refused.clone();
		app.listen("auth:unsupported-version", move |_| {
			*seen.lock().unwrap() = true;
		});
		deliver(app.handle(), report, sessions.borrow().as_ref());
		assert!(*refused.lock().unwrap());
	}
}

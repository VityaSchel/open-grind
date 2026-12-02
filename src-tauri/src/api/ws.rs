use std::future::Future;
use std::sync::atomic::Ordering;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::watch;
use tokio::time::timeout;

use crate::api::session_recovery::{
	profile_id_of, report_refresh_failure, SessionErrorPayload, SessionRecovery,
};
use crate::error::{AppError, BanInfo};
use crate::media::MediaProxy;
use crate::state::AppState;

pub fn spawn_ws_task(app: AppHandle) {
	{
		let app = app.clone();
		tauri::async_runtime::spawn(async move {
			let client = {
				let state = app.state::<AppState>();
				let Ok(c) = state.client() else { return };
				c.clone()
			};
			let mut rx = client.ws_receiver();
			loop {
				match rx.recv().await {
					Ok(event) => {
						let safe_type = event.event_type.replace('.', "_");
						app.emit(
							&format!("grindr:{safe_type}"),
							&event.payload,
						)
						.ok();
					}
					Err(RecvError::Lagged(skipped)) => {
						app.emit("ws:events-dropped", skipped).ok();
					}
					Err(RecvError::Closed) => break,
				}
			}
		});
	}

	{
		let app = app.clone();
		tauri::async_runtime::spawn(async move {
			let client = {
				let state = app.state::<AppState>();
				let Ok(c) = state.client() else { return };
				c.clone()
			};
			let mut rx = client.connection_state();
			emit_ws_state(&app, &rx.borrow());
			loop {
				if rx.changed().await.is_err() {
					break;
				}
				emit_ws_state(&app, &rx.borrow());
			}
		});
	}

	{
		let app = app.clone();
		tauri::async_runtime::spawn(async move {
			let client = {
				let state = app.state::<AppState>();
				let Ok(c) = state.client() else { return };
				c.clone()
			};
			let app = &app;
			follow_auth_events(
				client.auth_event_receiver(),
				client.session_receiver(),
				move |event, profile_id| {
					handle_auth_event(app, event, profile_id)
				},
			)
			.await;
		});
	}
}

async fn follow_auth_events<Handled: Future<Output = ()>>(
	mut events: broadcast::Receiver<grindr::AuthEvent>,
	mut sessions: watch::Receiver<Option<grindr::Session>>,
	mut handle: impl FnMut(grindr::AuthEvent, Option<u64>) -> Handled,
) {
	let mut profile_id = sessions
		.borrow_and_update()
		.as_ref()
		.and_then(profile_id_of);
	loop {
		tokio::select! {
			biased;
			event = events.recv() => match event {
				Ok(event) => handle(event, profile_id).await,
				// Terminal auth events clear the session before they are
				// sent, so nothing follows one and a lag can never evict it.
				Err(RecvError::Lagged(_)) => continue,
				Err(RecvError::Closed) => break,
			},
			changed = sessions.changed() => {
				if changed.is_err() {
					break;
				}
				if let Some(session) = sessions.borrow_and_update().as_ref() {
					profile_id = profile_id_of(session);
				}
			}
		}
	}
}

async fn handle_auth_event<R: Runtime>(
	app: &AppHandle<R>,
	event: grindr::AuthEvent,
	profile_id: Option<u64>,
) {
	match event {
		grindr::AuthEvent::SignedOut => {
			if !forget_ended_session(app, profile_id).await {
				return;
			}
			app.emit(
				"auth:session-error",
				SessionErrorPayload {
					message: "Session expired".to_owned(),
					unauthorized: true,
					kind: "Unauthorized".to_owned(),
					attempts: 0,
					transient: false,
					profile_id,
				},
			)
			.ok();
		}
		grindr::AuthEvent::RefreshFailed { message, kind, .. } => {
			report_refresh_failure(
				app,
				message,
				kind.is_transient(),
				profile_id,
			);
		}
		grindr::AuthEvent::RefreshRecovered => {
			app.emit("auth:session-ok", ()).ok();
		}
		grindr::AuthEvent::Banned(info) => {
			if !forget_ended_session(app, profile_id).await {
				return;
			}
			app.emit("auth:banned", BanInfo::from(info)).ok();
		}
		_ => {}
	}
}

async fn forget_ended_session<R: Runtime>(
	app: &AppHandle<R>,
	profile_id: Option<u64>,
) -> bool {
	let state = app.state::<AppState>();
	let media = app.state::<MediaProxy>();
	let account = super::auth::SignedInAccount { profile_id };
	match super::auth::end_session(app, &state, &media, Some(account)).await {
		Ok(ended) => ended,
		Err(e) => {
			tracing::error!(
				"[auth] could not rotate the device after the session ended: {e}"
			);
			true
		}
	}
}

fn emit_ws_state(app: &AppHandle, state: &grindr::WsConnectionState) {
	match state {
		grindr::WsConnectionState::Connected => {
			app.emit("ws:connected", ()).ok()
		}
		grindr::WsConnectionState::Disconnected => {
			app.emit("ws:disconnected", ()).ok()
		}
	};
}

#[tauri::command]
pub async fn ws_connect(
	state: tauri::State<'_, AppState>,
) -> Result<(), AppError> {
	state.client()?.connect().await;
	Ok(())
}

const RECONNECT_STEP_TIMEOUT: Duration = Duration::from_secs(3);

pub async fn wait_until_disconnected(
	states: &mut tokio::sync::watch::Receiver<grindr::WsConnectionState>,
) -> bool {
	timeout(
		RECONNECT_STEP_TIMEOUT,
		states.wait_for(|state| {
			*state == grindr::WsConnectionState::Disconnected
		}),
	)
	.await
	.is_ok()
}

#[tauri::command]
pub async fn ws_reconnect(
	state: tauri::State<'_, AppState>,
	recovery: tauri::State<'_, SessionRecovery>,
) -> Result<(), AppError> {
	let client = state.client()?;
	let mut states = client.connection_state();
	if *states.borrow_and_update() != grindr::WsConnectionState::Connected {
		return Ok(());
	}

	client.set_active(false);
	let stopped = wait_until_disconnected(&mut states).await;

	client.set_active(recovery.foreground.load(Ordering::SeqCst));
	if !stopped {
		return Err(AppError::Http("WS did not go down in time".to_owned()));
	}

	let _ = timeout(
		RECONNECT_STEP_TIMEOUT,
		states.wait_for(|state| *state == grindr::WsConnectionState::Connected),
	)
	.await;

	Ok(())
}

#[tauri::command]
pub async fn ws_send(
	state: tauri::State<'_, AppState>,
	command: grindr::WsCommand,
) -> Result<(), AppError> {
	let client = state.client()?;

	// The ws task holds the command receiver while it backs off, so a send only
	// errors once the client is gone: without this gate a command sent while
	// the socket is down buffers and lands on the next reconnect.
	if *client.connection_state().borrow()
		!= grindr::WsConnectionState::Connected
	{
		return Err(AppError::Http("WS not connected".to_owned()));
	}

	// `try_send`, so a backed-up buffer fails instead of parking the caller.
	client
		.ws_sender()
		.try_send(command)
		.map_err(|e| AppError::Http(format!("WS send failed: {e}")))
}

#[cfg(test)]
mod tests {
	use std::sync::atomic::AtomicBool;
	use std::sync::{Arc, OnceLock};

	use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
	use tauri::Listener;

	use super::*;
	use crate::voice::test_support::Rig;

	fn app_with_a_disconnected_client(
		session: Option<grindr::Session>,
	) -> tauri::App<MockRuntime> {
		let client =
			grindr::GrindrClient::new(grindr::DeviceInfo::generate(), session)
				.expect("client");
		let state = AppState {
			client: OnceLock::new(),
		};
		assert!(state.client.set(client).is_ok());

		mock_builder()
			.manage(state)
			.manage(SessionRecovery::default())
			.manage(MediaProxy::default())
			.manage(Rig::new().recorder.clone())
			.build(mock_context(noop_assets()))
			.expect("mock app")
	}

	#[tokio::test]
	async fn reconnecting_a_downed_socket_touches_neither_flag_nor_transport() {
		let app = app_with_a_disconnected_client(None);
		let client = app.state::<AppState>().client().unwrap().clone();
		let before = client.current_device().await.device_id;
		client.set_active(false);
		app.state::<SessionRecovery>()
			.foreground
			.store(true, Ordering::SeqCst);

		ws_reconnect(app.state::<AppState>(), app.state::<SessionRecovery>())
			.await
			.unwrap();

		assert!(
			!client.is_active(),
			"an early return must not resume a client the app deactivated"
		);
		assert_eq!(client.current_device().await.device_id, before);
	}

	fn session(profile_id: &str) -> Option<grindr::Session> {
		Some(grindr::Session {
			credentials: grindr::Credentials {
				email: "user@example.com".to_owned(),
				profile_id: Some(profile_id.to_owned()),
				auth_token: "auth-token".to_owned(),
				kind: grindr::SessionKind::Email,
				third_party_user_id: None,
			},
			token: None,
		})
	}

	struct Follower {
		events: broadcast::Sender<grindr::AuthEvent>,
		sessions: watch::Sender<Option<grindr::Session>>,
		ended: tokio::sync::mpsc::UnboundedReceiver<Option<u64>>,
		task: tokio::task::JoinHandle<()>,
	}

	async fn following(signed_in: Option<grindr::Session>) -> Follower {
		let (events, events_rx) = broadcast::channel(16);
		let (sessions, sessions_rx) = watch::channel(signed_in);
		let (named, ended) = tokio::sync::mpsc::unbounded_channel();
		let task = tokio::spawn(follow_auth_events(
			events_rx,
			sessions_rx,
			move |_, profile_id| {
				named.send(profile_id).unwrap();
				std::future::ready(())
			},
		));
		tokio::task::yield_now().await;
		Follower {
			events,
			sessions,
			ended,
			task,
		}
	}

	#[tokio::test]
	async fn a_session_that_ends_names_its_own_account_not_the_one_signed_in_after(
	) {
		for _ in 0..64 {
			let mut follower = following(session("101")).await;

			follower.sessions.send_replace(None);
			follower.events.send(grindr::AuthEvent::SignedOut).unwrap();
			follower.sessions.send_replace(session("202"));

			assert_eq!(follower.ended.recv().await, Some(Some(101)));
			follower.task.abort();
		}
	}

	#[tokio::test]
	async fn a_session_that_ends_names_the_account_that_signed_in_last() {
		let mut follower = following(None).await;
		for profile_id in ["101", "202"] {
			follower.sessions.send_replace(session(profile_id));
			tokio::task::yield_now().await;
			follower.sessions.send_replace(None);
			tokio::task::yield_now().await;
		}

		follower.events.send(grindr::AuthEvent::SignedOut).unwrap();

		assert_eq!(follower.ended.recv().await, Some(Some(202)));
		follower.task.abort();
	}

	fn reports(app: &tauri::App<MockRuntime>) -> Arc<AtomicBool> {
		let reported = Arc::new(AtomicBool::new(false));
		for event in ["auth:session-error", "auth:banned"] {
			let reported = reported.clone();
			app.listen(event, move |_| reported.store(true, Ordering::SeqCst));
		}
		reported
	}

	fn signed_in(app: &tauri::App<MockRuntime>) -> bool {
		app.state::<AppState>()
			.client()
			.unwrap()
			.session_receiver()
			.borrow()
			.is_some()
	}

	#[tokio::test]
	async fn an_ended_session_of_one_account_neither_ends_nor_reports_the_next_one(
	) {
		let app = app_with_a_disconnected_client(session("202"));
		let reported = reports(&app);

		handle_auth_event(
			app.handle(),
			grindr::AuthEvent::SignedOut,
			Some(101),
		)
		.await;

		assert!(!reported.load(Ordering::SeqCst));
		assert!(signed_in(&app));
	}

	#[cfg(any(
		target_os = "linux",
		all(target_os = "macos", not(feature = "keychain"))
	))]
	#[test]
	fn an_ended_session_of_the_signed_in_account_is_forgotten_and_reported() {
		crate::storage::test_support::with_file_store(|_| {
			let runtime = tokio::runtime::Runtime::new().unwrap();
			for (current, last_seen) in [
				(session("101"), Some(101)),
				(None, Some(101)),
				(None, Some(999)),
				(None, None),
			] {
				runtime.block_on(async {
					let app = app_with_a_disconnected_client(current);
					let reported = reports(&app);
					let named = Arc::new(std::sync::Mutex::new(None));
					let seen = named.clone();
					app.listen("auth:session-error", move |event| {
						let payload: serde_json::Value =
							serde_json::from_str(event.payload()).unwrap();
						*seen.lock().unwrap() =
							Some(payload["profileId"].clone());
					});

					handle_auth_event(
						app.handle(),
						grindr::AuthEvent::SignedOut,
						last_seen,
					)
					.await;

					assert!(reported.load(Ordering::SeqCst), "{last_seen:?}");
					assert!(!signed_in(&app));
					assert_eq!(
						*named.lock().unwrap(),
						Some(serde_json::json!(last_seen))
					);
				});
			}
		});
	}

	#[cfg(any(
		target_os = "linux",
		all(target_os = "macos", not(feature = "keychain"))
	))]
	#[test]
	fn a_session_the_server_cleared_is_forgotten_whichever_account_was_last_seen(
	) {
		crate::storage::test_support::with_file_store(|_| {
			let runtime = tokio::runtime::Runtime::new().unwrap();
			for last_seen in [Some(101), Some(999), None] {
				runtime.block_on(async {
					let app = app_with_a_disconnected_client(None);

					assert!(
						forget_ended_session(app.handle(), last_seen).await
					);
				});
			}
		});
	}

	#[tokio::test]
	async fn a_command_sent_while_disconnected_fails_without_queueing() {
		let app = app_with_a_disconnected_client(None);
		let sender = app.state::<AppState>().client().unwrap().ws_sender();
		let free_before = sender.capacity();

		let result = ws_send(
			app.state::<AppState>(),
			grindr::WsCommand {
				r#type: "chat.v1.message.send".to_owned(),
				ref_id: "ref-1".to_owned(),
				payload: serde_json::json!({}),
			},
		)
		.await;

		assert!(matches!(result, Err(AppError::Http(_))));
		assert_eq!(sender.capacity(), free_before);
	}
}

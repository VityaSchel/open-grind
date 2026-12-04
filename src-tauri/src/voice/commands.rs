use std::sync::Arc;

use tauri::ipc::{Channel, Invoke, InvokeBody, InvokeMessage};
use tauri::{AppHandle, Manager, Runtime, State, Webview};

use super::recorder::StartRequest;
use super::upload::{claim, upload, CONTENT_TYPE};
use super::{
	Finished, Refusal, Standing, StartOutcome, VoiceEvent, VoiceRecorder,
};
use crate::api::rest::{encode_response, RawResponse};
use crate::error::{AppError, MediaError};
use crate::state::AppState;
use crate::transfer::{TransferHold, TransferPurpose};
use crate::MAIN_WINDOW_LABEL;

fn is_main<R: Runtime>(webview: &Webview<R>) -> bool {
	webview.label() == MAIN_WINDOW_LABEL
}

pub(crate) fn expecting_starts<R: Runtime>(
	handler: impl Fn(Invoke<R>) -> bool + Send + Sync + 'static,
) -> impl Fn(Invoke<R>) -> bool + Send + Sync + 'static {
	move |invoke| {
		if let Some(attempt) = attempt_to_start(&invoke.message) {
			let webview = invoke.message.webview_ref();
			if let Some(voice) = webview.try_state::<VoiceRecorder>() {
				voice.expect(attempt);
			}
		}
		handler(invoke)
	}
}

fn attempt_to_start<R: Runtime>(message: &InvokeMessage<R>) -> Option<&str> {
	if message.command() != "voice_start" || !is_main(message.webview_ref()) {
		return None;
	}
	match message.payload() {
		InvokeBody::Json(payload) => payload.get("attempt")?.as_str(),
		InvokeBody::Raw(_) => None,
	}
}

#[tauri::command]
pub async fn voice_start<R: Runtime>(
	webview: Webview<R>,
	state: State<'_, AppState>,
	voice: State<'_, VoiceRecorder>,
	attempt: String,
	on_event: Channel<VoiceEvent>,
) -> Result<StartOutcome, AppError> {
	if !is_main(&webview) {
		return Ok(Refusal::Failed.into());
	}
	let sessions = state.client()?.session_receiver();
	Ok(voice
		.start(StartRequest {
			attempt,
			sessions,
			events: Arc::new(move |event| {
				let _ = on_event.send(event);
			}),
		})
		.await)
}

#[tauri::command]
pub async fn voice_begin<R: Runtime>(
	webview: Webview<R>,
	voice: State<'_, VoiceRecorder>,
	attempt: String,
) -> Result<bool, AppError> {
	Ok(is_main(&webview) && voice.begin(&attempt))
}

#[tauri::command]
pub async fn voice_finish<R: Runtime>(
	webview: Webview<R>,
	voice: State<'_, VoiceRecorder>,
	attempt: String,
) -> Result<Option<Finished>, AppError> {
	if !is_main(&webview) {
		return Ok(None);
	}
	Ok(voice.finish(&attempt).await)
}

#[tauri::command]
pub async fn voice_upload<R: Runtime>(
	webview: Webview<R>,
	app: AppHandle<R>,
	state: State<'_, AppState>,
	voice: State<'_, VoiceRecorder>,
	attempt: String,
) -> Result<String, AppError> {
	if !is_main(&webview) {
		return Err(MediaError::VoiceMessageGone.into());
	}
	let client = state.client()?;
	let claim = claim(&voice, &attempt)?;
	let _background = TransferHold::begin(&app, TransferPurpose::MediaUpload);
	let raw = upload(claim, client.session_receiver(), |outgoing| {
		client
			.request(grindr::Method::POST, &outgoing.path)
			.bytes(CONTENT_TYPE, outgoing.body)
			.send()
	})
	.await?
	.map_err(|error| AppError::from_client_error(error, client))?;
	if (200..300).contains(&raw.status) {
		voice.delivered(&attempt);
	}

	encode_response(&RawResponse {
		status: raw.status,
		body: raw.body,
	})
}

#[tauri::command]
pub async fn voice_cancel<R: Runtime>(
	webview: Webview<R>,
	voice: State<'_, VoiceRecorder>,
	attempt: Option<String>,
) -> Result<(), AppError> {
	if is_main(&webview) {
		match attempt {
			Some(attempt) => voice.cancel(&attempt),
			None => voice.cancel_everything(),
		}
	}
	Ok(())
}

#[tauri::command]
pub async fn voice_pong<R: Runtime>(
	webview: Webview<R>,
	voice: State<'_, VoiceRecorder>,
	attempt: String,
	showing: bool,
) -> Result<Standing, AppError> {
	if !is_main(&webview) {
		return Ok(Standing::Over);
	}
	Ok(voice.pong(&attempt, showing))
}

#[cfg(test)]
mod tests {
	use std::sync::{Mutex, OnceLock};

	use serde_json::json;
	use tauri::ipc::CallbackFn;
	use tauri::test::{
		get_ipc_response, mock_builder, mock_context, noop_assets, MockRuntime,
		INVOKE_KEY,
	};
	use tauri::webview::InvokeRequest;
	use tauri::WebviewWindowBuilder;

	use super::*;
	use crate::voice::test_support::{signed_in, Rig, PROFILE};

	const A: &str = "attempt-a";

	struct Page {
		rig: Rig,
		app: tauri::App<MockRuntime>,
		webview: Webview<MockRuntime>,
	}

	impl Page {
		fn in_window(label: &str) -> Self {
			let rig = Rig::new();
			let state = AppState {
				client: OnceLock::new(),
			};
			let client = grindr::GrindrClient::new(
				grindr::DeviceInfo::generate(),
				signed_in(PROFILE),
			)
			.expect("client");
			assert!(state.client.set(client).is_ok());
			let app = mock_builder()
				.manage(state)
				.manage(rig.recorder.clone())
				.build(mock_context(noop_assets()))
				.expect("mock app");
			let window =
				WebviewWindowBuilder::new(&app, label, Default::default())
					.build()
					.expect("window");
			let webview = AsRef::<Webview<_>>::as_ref(&window).clone();
			Self { rig, app, webview }
		}

		async fn start(&self) -> StartOutcome {
			self.rig.recorder.expect(A);
			self.start_unexpectedly().await
		}

		async fn start_unexpectedly(&self) -> StartOutcome {
			voice_start(
				self.webview.clone(),
				self.app.state(),
				self.app.state(),
				A.to_owned(),
				Channel::new(|_| Ok(())),
			)
			.await
			.expect("start")
		}

		async fn begin(&self) -> bool {
			voice_begin(self.webview.clone(), self.app.state(), A.to_owned())
				.await
				.expect("begin")
		}

		async fn finish(&self) -> Option<Finished> {
			voice_finish(self.webview.clone(), self.app.state(), A.to_owned())
				.await
				.expect("finish")
		}

		async fn pong(&self, showing: bool) -> Standing {
			voice_pong(
				self.webview.clone(),
				self.app.state(),
				A.to_owned(),
				showing,
			)
			.await
			.expect("pong")
		}

		async fn cancel(&self, attempt: Option<&str>) {
			voice_cancel(
				self.webview.clone(),
				self.app.state(),
				attempt.map(str::to_owned),
			)
			.await
			.expect("cancel");
		}

		async fn upload(&self) -> Result<String, AppError> {
			voice_upload(
				self.webview.clone(),
				self.app.handle().clone(),
				self.app.state(),
				self.app.state(),
				A.to_owned(),
			)
			.await
		}
	}

	#[tokio::test(start_paused = true)]
	async fn the_main_window_records_a_message() {
		let page = Page::in_window(MAIN_WINDOW_LABEL);

		assert_eq!(page.start().await, StartOutcome::Ready);
		assert!(page.begin().await);
		assert!(page.rig.say());
		assert!(page.rig.say());
		assert_eq!(page.pong(true).await, Standing::Recording);

		assert_eq!(page.finish().await, Some(Finished { duration_ms: 100 }));
	}

	fn asked_by_the_page(page: &Page, command: &str) -> bool {
		let handled = Arc::new(Mutex::new(None));
		let seen = handled.clone();
		let recorder = page.rig.recorder.clone();
		let app = mock_builder()
			.manage(recorder.clone())
			.invoke_handler(expecting_starts(move |invoke| {
				*seen.lock().expect("seen") = Some(recorder.expects(A));
				invoke.resolver.resolve(());
				true
			}))
			.build(mock_context(noop_assets()))
			.expect("mock app");
		let window = WebviewWindowBuilder::new(
			&app,
			page.webview.label(),
			Default::default(),
		)
		.build()
		.expect("window");
		get_ipc_response(
			&window,
			InvokeRequest {
				cmd: command.to_owned(),
				callback: CallbackFn(0),
				error: CallbackFn(1),
				url: "tauri://localhost".parse().expect("url"),
				body: json!({ "attempt": A, "onEvent": "__CHANNEL__:2" })
					.into(),
				headers: Default::default(),
				invoke_key: INVOKE_KEY.to_owned(),
			},
		)
		.expect("response");
		let expected = *handled.lock().expect("handled");
		expected.expect("the command was handled")
	}

	#[tokio::test]
	async fn a_start_is_expected_before_it_is_handled() {
		let page = Page::in_window(MAIN_WINDOW_LABEL);

		assert!(asked_by_the_page(&page, "voice_start"));
	}

	#[tokio::test]
	async fn only_a_start_of_the_main_window_is_expected() {
		let page = Page::in_window(MAIN_WINDOW_LABEL);
		assert!(!asked_by_the_page(&page, "voice_begin"));
		let page = Page::in_window("google-sign-in");
		assert!(!asked_by_the_page(&page, "voice_start"));
	}

	#[tokio::test(start_paused = true)]
	async fn a_start_of_a_page_that_is_gone_is_refused() {
		let page = Page::in_window(MAIN_WINDOW_LABEL);

		assert_eq!(page.start_unexpectedly().await, Refusal::Canceled.into());

		assert_eq!(page.rig.opens(), 0);
	}

	#[tokio::test(start_paused = true)]
	async fn another_window_cannot_start_recording() {
		let page = Page::in_window("google-sign-in");

		assert_eq!(page.start().await, Refusal::Failed.into());

		assert_eq!(page.rig.opens(), 0);
	}

	#[tokio::test(start_paused = true)]
	async fn another_window_has_no_say_in_a_recording() {
		let page = Page::in_window("google-sign-in");
		assert_eq!(page.rig.start(A).await, StartOutcome::Ready);

		assert!(!page.begin().await);
		assert!(page.rig.begin(A));
		assert!(page.rig.say());
		assert_eq!(page.pong(false).await, Standing::Over);
		page.cancel(None).await;
		page.cancel(Some(A)).await;
		assert_eq!(page.finish().await, None);
		assert!(page.rig.say());

		assert!(page.rig.recorder.finish(A).await.is_some());
		assert!(page.upload().await.is_err());
		assert!(page.rig.recorder.claim(A).is_some());
	}

	#[tokio::test(start_paused = true)]
	async fn the_page_cancels_one_attempt_or_everything() {
		for attempt in [None, Some(A)] {
			let page = Page::in_window(MAIN_WINDOW_LABEL);
			assert_eq!(page.start().await, StartOutcome::Ready);

			page.cancel(attempt).await;

			assert!(!page.rig.say());
			assert!(!page.begin().await);
		}
	}

	#[tokio::test(start_paused = true)]
	async fn an_unknown_attempt_cannot_be_uploaded() {
		let page = Page::in_window(MAIN_WINDOW_LABEL);

		assert!(matches!(
			page.upload().await,
			Err(AppError::Media(MediaError::VoiceMessageGone))
		));
	}

	#[tokio::test(start_paused = true)]
	async fn a_message_is_not_uploaded_after_its_author_signed_out() {
		let page = Page::in_window(MAIN_WINDOW_LABEL);
		assert_eq!(page.start().await, StartOutcome::Ready);
		assert!(page.begin().await);
		assert!(page.rig.say());
		assert!(page.finish().await.is_some());
		let state = page.app.state::<AppState>();
		state.client().expect("client").sign_out().await;

		assert!(matches!(page.upload().await, Err(AppError::SessionCleared)));
		page.rig.settle().await;
		assert!(page.rig.recorder.claim(A).is_none());
	}
}

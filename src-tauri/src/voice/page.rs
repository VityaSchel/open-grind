#[cfg(any(target_os = "windows", target_os = "linux"))]
use tauri::WebviewWindow;
use tauri::{AppHandle, Manager, RunEvent, Runtime, Webview, WindowEvent};

use tauri::webview::{PageLoadEvent, PageLoadPayload};

use super::{EndReason, VoiceRecorder};
use crate::MAIN_WINDOW_LABEL;

pub(crate) fn loaded<R: Runtime>(
	webview: &Webview<R>,
	payload: &PageLoadPayload<'_>,
) {
	match payload.event() {
		PageLoadEvent::Started => gone(webview.app_handle(), webview.label()),
		PageLoadEvent::Finished => {}
	}
}

fn gone<R: Runtime>(app: &AppHandle<R>, label: &str) {
	if label != MAIN_WINDOW_LABEL {
		return;
	}
	if let Some(voice) = app.try_state::<VoiceRecorder>() {
		voice.end_all(EndReason::Closed);
	}
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) fn crashed<R: Runtime>(webview: &Webview<R>) {
	gone(webview.app_handle(), webview.label());
	if let Err(error) = webview.reload() {
		tracing::error!("[voice] cannot reload a crashed page: {error}");
	}
}

pub(crate) fn event<R: Runtime>(app: &AppHandle<R>, event: &RunEvent) {
	match event {
		RunEvent::Exit | RunEvent::ExitRequested { .. } => {
			gone(app, MAIN_WINDOW_LABEL);
		}
		RunEvent::WindowEvent {
			label,
			event: WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed,
			..
		} => gone(app, label),
		_ => {}
	}
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(crate) fn watch_for_crashes<R: Runtime>(window: &WebviewWindow<R>) {
	let app = window.app_handle().clone();
	let label = window.label().to_owned();
	let dispatched = window.with_webview(move |webview| {
		platform::on_crash(&webview, move || gone(&app, &label));
	});
	if let Err(error) = dispatched {
		tracing::warn!("[voice] cannot watch the page for crashes: {error}");
	}
}

#[cfg(target_os = "linux")]
mod platform {
	use webkit2gtk::WebViewExt;

	pub fn on_crash(
		webview: &tauri::webview::PlatformWebview,
		crashed: impl Fn() + 'static,
	) {
		webview
			.inner()
			.connect_web_process_terminated(move |_, _| crashed());
	}
}

#[cfg(target_os = "windows")]
mod platform {
	use webview2_com::Microsoft::Web::WebView2::Win32::{
		COREWEBVIEW2_PROCESS_FAILED_KIND,
		COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
		COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
	};
	use webview2_com::ProcessFailedEventHandler;

	pub fn on_crash(
		webview: &tauri::webview::PlatformWebview,
		crashed: impl Fn() + 'static,
	) {
		if let Err(error) = install(webview, crashed) {
			tracing::warn!("[voice] cannot watch for a page crash: {error}");
		}
	}

	fn install(
		webview: &tauri::webview::PlatformWebview,
		crashed: impl Fn() + 'static,
	) -> windows_core::Result<()> {
		let core = unsafe { webview.controller().CoreWebView2()? };
		let mut token = 0i64;
		unsafe {
			core.add_ProcessFailed(
				&ProcessFailedEventHandler::create(Box::new(move |_, args| {
					let Some(args) = args else {
						return Ok(());
					};
					let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
					args.ProcessFailedKind(&mut kind)?;
					if page_exited(kind) {
						crashed();
					}
					Ok(())
				})),
				&mut token,
			)
		}
	}

	fn page_exited(kind: COREWEBVIEW2_PROCESS_FAILED_KIND) -> bool {
		[
			COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
			COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
		]
		.contains(&kind)
	}

	#[cfg(test)]
	mod tests {
		use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE;

		use super::*;

		#[test]
		fn a_page_that_is_only_busy_has_not_crashed() {
			assert!(page_exited(
				COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
			));
			assert!(page_exited(
				COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
			));
			assert!(!page_exited(
				COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE
			));
		}
	}
}

#[cfg(test)]
mod tests {
	use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};

	use super::*;
	use crate::voice::test_support::Rig;
	use crate::voice::VoiceEvent;

	const A: &str = "attempt-a";

	async fn recording() -> (Rig, tauri::App<MockRuntime>) {
		let rig = Rig::new();
		let app = mock_builder()
			.manage(rig.recorder.clone())
			.build(mock_context(noop_assets()))
			.expect("mock app");
		rig.record(A).await;
		(rig, app)
	}

	async fn assert_closed(rig: &Rig) {
		assert!(!rig.say());
		rig.settle().await;
		assert_eq!(
			rig.closing_words(),
			[VoiceEvent::Ended {
				reason: EndReason::Closed
			}]
		);
	}

	#[tokio::test(start_paused = true)]
	async fn a_page_that_is_gone_ends_the_recording() {
		let (rig, app) = recording().await;

		gone(app.handle(), MAIN_WINDOW_LABEL);

		assert_closed(&rig).await;
	}

	#[tokio::test(start_paused = true)]
	async fn a_sign_in_window_that_loads_a_page_changes_nothing() {
		let (rig, app) = recording().await;

		gone(app.handle(), "google-sign-in");
		rig.settle().await;

		assert!(rig.say());
		assert_eq!(rig.closing_words(), []);
	}

	#[tokio::test(start_paused = true)]
	async fn quitting_ends_the_recording() {
		let (rig, app) = recording().await;

		event(app.handle(), &RunEvent::Ready);
		assert!(rig.say());
		event(app.handle(), &RunEvent::Exit);

		assert_closed(&rig).await;
	}

	#[tokio::test]
	async fn a_page_that_loads_before_the_recorder_exists_is_ignored() {
		let app = mock_builder()
			.build(mock_context(noop_assets()))
			.expect("mock app");

		gone(app.handle(), MAIN_WINDOW_LABEL);
		event(app.handle(), &RunEvent::Exit);
	}
}

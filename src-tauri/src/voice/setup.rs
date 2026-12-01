use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tauri::AppHandle;
#[cfg(target_os = "android")]
use tauri::Manager;

use super::capture::microphone;
use super::encoding::AdtsEncoder;
use super::recorder::Surroundings;
use super::supervisor::{MainThread, SystemWallClock};
use super::VoiceRecorder;
#[cfg(target_os = "android")]
use crate::MAIN_WINDOW_LABEL;

struct AppMainThread(AppHandle);

#[cfg(target_os = "android")]
impl MainThread for AppMainThread {
	fn prove_alive(&self, alive: Arc<AtomicBool>) {
		let Some(window) = self.0.get_webview_window(MAIN_WINDOW_LABEL) else {
			return;
		};
		let _ = window.with_webview(move |webview| {
			webview.jni_handle().exec(move |_env, _activity, _view| {
				alive.store(true, Ordering::SeqCst);
			});
		});
	}
}

#[cfg(any(
	target_os = "ios",
	target_os = "macos",
	target_os = "windows",
	target_os = "linux",
	target_os = "dragonfly",
	target_os = "freebsd",
	target_os = "netbsd",
	target_os = "openbsd"
))]
impl MainThread for AppMainThread {
	fn prove_alive(&self, alive: Arc<AtomicBool>) {
		let _ = self
			.0
			.run_on_main_thread(move || alive.store(true, Ordering::SeqCst));
	}
}

pub(crate) fn recorder(app: &AppHandle) -> VoiceRecorder {
	VoiceRecorder::new(Surroundings {
		microphone: microphone(app),
		main_thread: Arc::new(AppMainThread(app.clone())),
		wall_clock: Arc::new(SystemWallClock),
		new_encoder: Arc::new(AdtsEncoder::boxed),
		runtime: tauri::async_runtime::handle().inner().clone(),
	})
}

#[cfg(test)]
mod tests {
	use crate::pin_support::{braced_block, squashed};

	const THIS: &str = include_str!("setup.rs");

	#[test]
	fn on_android_the_thread_that_runs_the_page_proves_that_it_is_alive() {
		let android =
			braced_block(THIS, "setup.rs", "impl MainThread for AppMainThread");

		assert!(
			squashed(android).contains(
				"webview.jni_handle().exec(move|_env,_activity,_view|{alive.store("
			),
			"{android}"
		);
	}
}

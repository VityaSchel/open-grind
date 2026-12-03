use tauri::{Runtime, WebviewWindow};

#[cfg(any(target_os = "android", target_os = "ios", target_os = "macos"))]
pub fn deny<R: Runtime>(_refused_inside_wry: &WebviewWindow<R>) {}

#[cfg(any(
	target_os = "dragonfly",
	target_os = "freebsd",
	target_os = "netbsd",
	target_os = "openbsd"
))]
pub fn deny<R: Runtime>(_refused_by_webkit_by_default: &WebviewWindow<R>) {}

#[cfg(target_os = "linux")]
pub fn deny<R: Runtime>(window: &WebviewWindow<R>) {
	let dispatched =
		window.with_webview(|webview| linux::refuse_capture(&webview.inner()));
	if let Err(error) = dispatched {
		tracing::warn!("[page-mic] could not reach the webview: {error}");
	}
}

#[cfg(target_os = "windows")]
pub fn deny<R: Runtime>(window: &WebviewWindow<R>) {
	let dispatched = window.with_webview(|webview| {
		if let Err(error) = windows::refuse_capture(&webview.controller()) {
			tracing::warn!("[page-mic] left at the default prompt: {error}");
		}
	});
	if let Err(error) = dispatched {
		tracing::warn!("[page-mic] could not reach the webview: {error}");
	}
}

#[cfg(target_os = "linux")]
mod linux {
	use webkit2gtk::glib::prelude::ObjectExt;
	use webkit2gtk::{
		PermissionRequestExt, SettingsExt, UserMediaPermissionRequest, WebView,
		WebViewExt,
	};

	pub fn refuse_capture(webview: &WebView) {
		if let Some(settings) = WebViewExt::settings(webview) {
			settings.set_enable_media_stream(false);
		}
		webview.connect_permission_request(|_, request| {
			let captures = request.is::<UserMediaPermissionRequest>();
			if captures {
				request.deny();
			}
			captures
		});
	}
}

#[cfg(target_os = "windows")]
mod windows {
	use webview2_com::Microsoft::Web::WebView2::Win32::{
		ICoreWebView2Controller, ICoreWebView2PermissionRequestedEventArgs,
		COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_KIND_CAMERA,
		COREWEBVIEW2_PERMISSION_KIND_MICROPHONE,
		COREWEBVIEW2_PERMISSION_STATE_DENY,
	};
	use webview2_com::PermissionRequestedEventHandler;

	pub fn refuse_capture(
		controller: &ICoreWebView2Controller,
	) -> windows_core::Result<()> {
		let core = unsafe { controller.CoreWebView2()? };
		let mut token = 0i64;
		unsafe {
			core.add_PermissionRequested(
				&PermissionRequestedEventHandler::create(Box::new(
					|_, args| match args {
						Some(args) => answer(&args),
						None => Ok(()),
					},
				)),
				&mut token,
			)
		}
	}

	fn answer(
		args: &ICoreWebView2PermissionRequestedEventArgs,
	) -> windows_core::Result<()> {
		let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
		unsafe { args.PermissionKind(&mut kind)? };
		if captures(kind) {
			unsafe { args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)? };
		}
		Ok(())
	}

	fn captures(kind: COREWEBVIEW2_PERMISSION_KIND) -> bool {
		[
			COREWEBVIEW2_PERMISSION_KIND_MICROPHONE,
			COREWEBVIEW2_PERMISSION_KIND_CAMERA,
		]
		.contains(&kind)
	}

	#[cfg(test)]
	mod tests {
		use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ;

		use super::*;

		#[test]
		fn microphone_and_camera_are_refused_but_the_clipboard_is_not() {
			assert!(captures(COREWEBVIEW2_PERMISSION_KIND_MICROPHONE));
			assert!(captures(COREWEBVIEW2_PERMISSION_KIND_CAMERA));
			assert!(!captures(COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ));
		}
	}
}

#[cfg(test)]
mod tests {
	const WRY_PATCH: &str = include_str!("../../patches/wry@0.55.1.patch");
	const MAIN_WINDOW: &str = include_str!("../lib.rs");
	const SIGN_IN_WINDOWS: &str = include_str!("../api/oauth.rs");

	fn hunks_of(path: &str, dropped_marker: char) -> String {
		let start = format!("a/{path} ");
		WRY_PATCH
			.split("diff --git ")
			.find(|section| section.starts_with(&start))
			.unwrap_or_else(|| panic!("{path} is not patched"))
			.lines()
			.skip_while(|line| !line.starts_with("@@"))
			.filter(|line| !line.starts_with(dropped_marker))
			.map(|line| line.trim_start_matches(['+', '-', ' ']))
			.collect::<Vec<_>>()
			.join("\n")
	}

	fn pristine(path: &str) -> String {
		hunks_of(path, '+')
	}

	fn patched(path: &str) -> String {
		hunks_of(path, '-')
	}

	#[test]
	fn android_refuses_a_page_that_asks_to_capture_without_prompting() {
		let path = "src/android/kotlin/RustWebChromeClient.kt";
		let prompt = "permissionLauncher.launch(permissions)";
		let refusal = "\
if (permissionList.isNotEmpty() && isRequestPermissionRequired) {
request.deny()
} else {
";

		assert!(pristine(path).contains(prompt));
		assert!(!patched(path).contains(prompt));
		assert!(!pristine(path).contains(refusal));
		assert!(patched(path).contains(refusal));
	}

	#[test]
	fn apple_refuses_a_page_that_asks_to_capture() {
		let path = "src/wkwebview/class/wry_web_view_ui_delegate.rs";
		let grant = "(*decision_handler).call((WKPermissionDecision::Grant,));";
		let deny = "(*decision_handler).call((WKPermissionDecision::Deny,));";

		assert!(pristine(path).contains(grant));
		assert!(!patched(path).contains(grant));
		assert!(patched(path).contains(deny));
	}

	#[test]
	fn the_main_window_refuses_capture_as_soon_as_it_is_built() {
		let (_, after_build) = MAIN_WINDOW
			.split_once("let window = builder.build()?;")
			.expect("the main window is built in lib.rs");

		assert!(after_build
			.trim_start()
			.starts_with("voice::page_microphone::deny(&window);"));
	}

	#[test]
	fn sign_in_windows_refuse_capture_before_they_are_waited_on() {
		let (_, wait) = SIGN_IN_WINDOWS
			.split_once("pub async fn await_sign_in")
			.expect("sign-in windows share await_sign_in");
		let refused = wait
			.find("crate::voice::page_microphone::deny(wait.window);")
			.expect("sign-in windows refuse capture");
		let waited_on = wait.find("answer_in_time(").expect("the wait itself");

		assert!(refused < waited_on);
	}
}

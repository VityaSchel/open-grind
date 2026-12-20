use std::sync::Arc;

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use tokio::sync::oneshot;

use crate::api::oauth::{
	await_sign_in, is_allowed_target, new_nonce, without_secrets, SignInWait,
};
use crate::error::AppError;
#[cfg(any(desktop, target_os = "ios"))]
use crate::native_strings::NativeText;

use super::dialog::{authorize_url, is_redirect_url, result_from_redirect};
use super::AppleOauthBridge;

const WINDOW_LABEL: &str = "apple-oauth";
const WINDOW_INNER_SIZE: (f64, f64) = (600.0, 720.0);
const HIDE_PASSKEYS: &str = "delete window.PublicKeyCredential;";

pub async fn fetch_authorization_code(
	app: &AppHandle,
	bridge: Arc<AppleOauthBridge>,
) -> Result<String, AppError> {
	let rx = bridge.begin()?;
	run_flow(app, &bridge, rx).await.inspect_err(|_| {
		bridge.abort();
	})
}

async fn run_flow(
	app: &AppHandle,
	bridge: &Arc<AppleOauthBridge>,
	rx: oneshot::Receiver<Result<String, String>>,
) -> Result<String, AppError> {
	if let Some(stale) = app.get_webview_window(WINDOW_LABEL) {
		let _ = stale.close();
	}

	let state = new_nonce();
	let (window_width, window_height) = WINDOW_INNER_SIZE;
	let bridge_for_nav = bridge.clone();
	let state_for_nav = state.clone();

	let builder = WebviewWindowBuilder::new(
		app,
		WINDOW_LABEL,
		WebviewUrl::External(authorize_url(&state)?),
	)
	.inner_size(window_width, window_height)
	.initialization_script(HIDE_PASSKEYS)
	.incognito(true)
	.general_autofill_enabled(false)
	.on_navigation(move |url| {
		if !is_allowed_target(url) {
			tracing::warn!("[apple-oauth] refused {}", without_secrets(url));
			return false;
		}
		if !is_redirect_url(url) {
			tracing::debug!(
				"[apple-oauth] navigating {}",
				without_secrets(url)
			);
			return true;
		}
		bridge_for_nav.fulfill(result_from_redirect(url, &state_for_nav));
		false
	});

	// Apple's page has dark text and leaves its background to the browser
	#[cfg(target_os = "ios")]
	let builder = crate::api::oauth::sheet::prepare(
		builder.user_agent(&crate::api::oauth::user_agent::iphone_safari()),
	)
	.background_color(tauri::window::Color(255, 255, 255, 255));

	#[cfg(desktop)]
	let builder = builder
		.user_agent(crate::api::oauth::user_agent::MAC_SAFARI)
		.title(
			crate::app_language::native_strings(app)
				.text(NativeText::AppleSignInTitle),
		);

	#[cfg(target_os = "android")]
	let builder = builder
		.background_color(tauri::window::Color(255, 255, 255, 255))
		.activity_name("AppleOauthActivity")
		.created_by_activity_name(
			crate::api::oauth::android::creator_activity(app),
		);

	#[cfg(target_os = "windows")]
	let builder =
		builder.data_directory(crate::api::oauth::oauth_data_dir(app, &state)?);

	let window = builder.build().map_err(|e| {
		AppError::Http(format!("failed to open sign-in window: {e}"))
	})?;

	let result = await_sign_in(SignInWait {
		window: &window,
		bridge,
		answer: rx,
		#[cfg(target_os = "ios")]
		title: crate::app_language::native_strings(app)
			.text(NativeText::AppleSignInTitle),
	})
	.await;

	let _ = window.clear_all_browsing_data();
	let _ = window.close();
	#[cfg(target_os = "android")]
	crate::api::oauth::android::dismiss::<super::Apple, _>(app).await;

	result.map_err(AppError::Auth)
}

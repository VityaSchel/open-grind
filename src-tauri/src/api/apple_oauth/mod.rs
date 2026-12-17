mod dialog;
mod web;

use std::sync::Arc;

use tauri::{AppHandle, Manager, Runtime};

use crate::api::oauth::{OauthBridge, OauthProvider};
use crate::error::AppError;

pub struct Apple;

impl OauthProvider for Apple {}

pub type AppleOauthBridge = OauthBridge<Apple>;

pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
	tauri::plugin::Builder::new("apple-oauth")
		.setup(|app, _api| {
			app.manage(Arc::new(AppleOauthBridge::new()));
			#[cfg(target_os = "android")]
			{
				let handle = _api.register_android_plugin(
					"org.opengrind.appleoauth",
					"AppleOauthPlugin",
				)?;
				app.manage(
					crate::api::oauth::android::SignInActivity::<Apple>::new(
						handle,
					),
				);
			}
			Ok(())
		})
		.build()
}

pub async fn forget_sign_in_profile<R: Runtime>(app: &AppHandle<R>) {
	#[cfg(target_os = "android")]
	crate::api::oauth::android::clear_profile::<Apple, R>(app).await;
	#[cfg(any(target_os = "ios", desktop))]
	let _ = app;
}

pub async fn fetch_apple_authorization_code(
	app: &AppHandle,
) -> Result<String, AppError> {
	let bridge = app.state::<Arc<AppleOauthBridge>>().inner().clone();
	web::fetch_authorization_code(app, bridge).await
}

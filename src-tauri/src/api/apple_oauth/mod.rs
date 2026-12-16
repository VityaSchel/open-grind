mod dialog;
mod web;

use std::sync::Arc;

use tauri::{AppHandle, Manager};

use crate::api::oauth::{OauthBridge, OauthProvider};
use crate::error::AppError;

pub struct Apple;

impl OauthProvider for Apple {}

pub type AppleOauthBridge = OauthBridge<Apple>;

pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
	tauri::plugin::Builder::new("apple-oauth")
		.setup(|app, _api| {
			app.manage(Arc::new(AppleOauthBridge::new()));
			Ok(())
		})
		.build()
}

pub async fn fetch_apple_authorization_code(
	app: &AppHandle,
) -> Result<String, AppError> {
	let bridge = app.state::<Arc<AppleOauthBridge>>().inner().clone();
	web::fetch_authorization_code(app, bridge).await
}

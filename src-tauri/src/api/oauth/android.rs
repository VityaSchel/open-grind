use std::marker::PhantomData;

use tauri::plugin::PluginHandle;
use tauri::{AppHandle, Manager, Runtime, Wry};

use super::OauthProvider;

pub struct SignInActivity<P: OauthProvider> {
	handle: PluginHandle<Wry>,
	provider: PhantomData<P>,
}

impl<P: OauthProvider> SignInActivity<P> {
	pub fn new(handle: PluginHandle<Wry>) -> Self {
		Self {
			handle,
			provider: PhantomData,
		}
	}
}

/// The Activity the sign-in window is opened from, so closing it returns there.
pub fn creator_activity(app: &AppHandle) -> String {
	app.get_webview_window(crate::MAIN_WINDOW_LABEL)
		.and_then(|main| main.activity_name().ok())
		.unwrap_or_else(|| "MainActivity".to_owned())
}

/// The Activity only clears the profile on its next launch, so sign-out must.
pub async fn clear_profile<P: OauthProvider, R: Runtime>(app: &AppHandle<R>) {
	invoke::<P, R>(app, "clearProfile").await;
}

/// Closing the webview window does not finish the Activity hosting it.
pub async fn dismiss<P: OauthProvider, R: Runtime>(app: &AppHandle<R>) {
	invoke::<P, R>(app, "dismiss").await;
}

async fn invoke<P: OauthProvider, R: Runtime>(
	app: &AppHandle<R>,
	command: &str,
) {
	let Some(activity) = app.try_state::<SignInActivity<P>>() else {
		return;
	};
	let handle = activity.handle.clone();
	if let Err(e) = handle
		.run_mobile_plugin_async::<serde_json::Value>(command, ())
		.await
	{
		tracing::warn!(
			"[oauth] {} plugin command {command} failed: {e}",
			std::any::type_name::<P>()
		);
	}
}

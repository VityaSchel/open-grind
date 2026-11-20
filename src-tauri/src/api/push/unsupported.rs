use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Wry};

use super::{
	Announcement, FastSource, NotificationPermission, PushCategory, PushError,
	PushMode, PushSignal, RelayCommit, RelayStatus,
};

pub fn plugin() -> TauriPlugin<Wry> {
	Builder::new("push").build()
}

pub async fn addon_ready(_app: &AppHandle) -> Result<(), PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn token(_app: &AppHandle) -> Result<String, PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn delete_token(_app: &AppHandle) -> Result<(), PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn notifications_enabled(
	_app: &AppHandle,
) -> Result<bool, PushError> {
	Ok(false)
}

pub async fn set_notifications_enabled(
	_app: &AppHandle,
	_enabled: bool,
) -> Result<(), PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn open_notification_settings(
	_app: &AppHandle,
) -> Result<(), PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn dismiss_conversation(
	_app: &AppHandle,
	_conversation_id: String,
	_message_id: Option<String>,
) -> Result<(), PushError> {
	Ok(())
}

pub async fn shown_conversations(
	_app: &AppHandle,
) -> Result<Vec<String>, PushError> {
	Ok(Vec::new())
}

pub async fn mode(_app: &AppHandle) -> Result<PushMode, PushError> {
	Ok(PushMode::Slow)
}

pub async fn set_mode(
	_app: &AppHandle,
	_mode: PushMode,
) -> Result<(), PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn fast_source(
	_app: &AppHandle,
) -> Result<Option<FastSource>, PushError> {
	Ok(None)
}

pub async fn set_fast_source(
	_app: &AppHandle,
	_source: FastSource,
) -> Result<(), PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn play_services(_app: &AppHandle) -> Result<bool, PushError> {
	Ok(false)
}

pub async fn relay_begin(_app: &AppHandle) -> Result<(), PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn relay_save_config(_app: &AppHandle) -> Result<bool, PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn relay_share_config(_app: &AppHandle) -> Result<(), PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn relay_await(_app: &AppHandle) -> Result<(), PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn relay_commit(
	_app: &AppHandle,
	_code: String,
	_profile_id: String,
) -> Result<RelayCommit, PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn relay_register(_app: &AppHandle) -> Result<(), PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn relay_unregister(_app: &AppHandle) -> Result<(), PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn relay_cancel(_app: &AppHandle) -> Result<(), PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn relay_forget(_app: &AppHandle) -> Result<(), PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn relay_drop_orphans(_app: &AppHandle) -> Result<(), PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn relay_status(_app: &AppHandle) -> Result<RelayStatus, PushError> {
	Ok(RelayStatus {
		paired: false,
		broken: false,
	})
}

pub async fn categories(
	_app: &AppHandle,
) -> Result<Vec<PushCategory>, PushError> {
	Ok(Vec::new())
}

pub async fn set_category(
	_app: &AppHandle,
	_category: String,
	_enabled: bool,
) -> Result<(), PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn open_category_settings(
	_app: &AppHandle,
	_category: String,
) -> Result<(), PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn notification_permission(
	_app: &AppHandle,
) -> Result<NotificationPermission, PushError> {
	Ok(NotificationPermission::settled(false))
}

pub async fn request_notification_permission(
	_app: &AppHandle,
) -> Result<NotificationPermission, PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn notify(
	_app: &AppHandle,
	_announcement: Announcement,
) -> Result<(), PushError> {
	Err(PushError::UnsupportedPlatform)
}

pub async fn take_deeplink(
	_app: &AppHandle,
) -> Result<Option<String>, PushError> {
	Ok(None)
}

pub async fn deeplink_pending(_app: &AppHandle) -> Result<bool, PushError> {
	Ok(false)
}

pub fn watch(
	_app: &AppHandle,
	_on_event: tauri::ipc::Channel<PushSignal>,
) -> Result<(), PushError> {
	Err(PushError::UnsupportedPlatform)
}

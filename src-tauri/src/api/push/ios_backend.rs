use tauri::ipc::Channel;
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Wry};

use super::delivery::{this_build, IosDelivery};
pub use super::direct::{
	relay_drop_orphans, relay_enable, relay_forget, relay_maintain,
	relay_register, relay_status, relay_unregister, set_category,
};
use super::{
	direct, taps, Announcement, FastSource, NotificationPermission,
	PushCategory, PushError, PushMode, PushSignal,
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

pub async fn notifications_enabled(app: &AppHandle) -> Result<bool, PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => Ok(direct::notifications_enabled(app)),
		Some(IosDelivery::Helper) | None => Ok(false),
	}
}

pub async fn set_notifications_enabled(
	app: &AppHandle,
	enabled: bool,
) -> Result<(), PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => {
			direct::set_notifications_enabled(app, enabled);
			Ok(())
		}
		Some(IosDelivery::Helper) | None => Err(PushError::UnsupportedPlatform),
	}
}

pub async fn open_notification_settings(
	app: &AppHandle,
) -> Result<(), PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => {
			direct::open_notification_settings(app);
			Ok(())
		}
		Some(IosDelivery::Helper) | None => Err(PushError::UnsupportedPlatform),
	}
}

pub async fn dismiss_conversation(
	_app: &AppHandle,
	conversation_id: String,
	_message_id: Option<String>,
) -> Result<(), PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => {
			direct::dismiss_conversation(&conversation_id);
			Ok(())
		}
		Some(IosDelivery::Helper) | None => Ok(()),
	}
}

pub async fn shown_conversations(
	_app: &AppHandle,
) -> Result<Vec<String>, PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => Ok(direct::shown_conversations().await),
		Some(IosDelivery::Helper) | None => Ok(Vec::new()),
	}
}

pub async fn mode(app: &AppHandle) -> Result<PushMode, PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => Ok(direct::mode(app)),
		Some(IosDelivery::Helper) | None => Ok(PushMode::Slow),
	}
}

pub async fn set_mode(
	app: &AppHandle,
	mode: PushMode,
) -> Result<(), PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => {
			direct::set_mode(app, mode);
			Ok(())
		}
		Some(IosDelivery::Helper) | None => Err(PushError::UnsupportedPlatform),
	}
}

pub async fn fast_source(
	app: &AppHandle,
) -> Result<Option<FastSource>, PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => Ok(direct::fast_source(app)),
		Some(IosDelivery::Helper) | None => Ok(None),
	}
}

pub async fn set_fast_source(
	app: &AppHandle,
	source: FastSource,
) -> Result<(), PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => direct::set_fast_source(app, source),
		Some(IosDelivery::Helper) | None => Err(PushError::UnsupportedPlatform),
	}
}

pub async fn play_services(_app: &AppHandle) -> Result<bool, PushError> {
	Ok(false)
}

pub async fn relay_cancel(app: &AppHandle) -> Result<(), PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => {
			direct::relay_cancel(app);
			Ok(())
		}
		Some(IosDelivery::Helper) | None => Err(PushError::UnsupportedPlatform),
	}
}

pub async fn categories(
	app: &AppHandle,
) -> Result<Vec<PushCategory>, PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => direct::categories(app),
		Some(IosDelivery::Helper) | None => Ok(Vec::new()),
	}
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
	match this_build() {
		Some(IosDelivery::Direct) => direct::notification_permission().await,
		Some(IosDelivery::Helper) | None => {
			Ok(NotificationPermission::settled(false))
		}
	}
}

pub async fn request_notification_permission(
	_app: &AppHandle,
) -> Result<NotificationPermission, PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => {
			direct::request_notification_permission().await
		}
		Some(IosDelivery::Helper) | None => Err(PushError::UnsupportedPlatform),
	}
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
	match this_build() {
		Some(IosDelivery::Direct | IosDelivery::Helper) => {
			Ok(taps::take_deeplink())
		}
		None => Ok(None),
	}
}

pub async fn deeplink_pending(_app: &AppHandle) -> Result<bool, PushError> {
	match this_build() {
		Some(IosDelivery::Direct | IosDelivery::Helper) => {
			Ok(taps::deeplink_pending())
		}
		None => Ok(false),
	}
}

pub fn watch(
	_app: &AppHandle,
	on_event: Channel<PushSignal>,
) -> Result<(), PushError> {
	match this_build() {
		Some(IosDelivery::Direct | IosDelivery::Helper) => {
			taps::watch(on_event);
			Ok(())
		}
		None => Err(PushError::UnsupportedPlatform),
	}
}

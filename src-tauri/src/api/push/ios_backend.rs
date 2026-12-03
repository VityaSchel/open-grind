use tauri::ipc::Channel;
use tauri::AppHandle;

use super::delivery::{this_build, IosDelivery};
use super::{
	direct, unsupported, Announcement, FastSource, NotificationPermission,
	PushCategory, PushError, PushMode, PushSignal, RelayStatus,
};

pub use unsupported::plugin;

pub async fn addon_ready(app: &AppHandle) -> Result<(), PushError> {
	unsupported::addon_ready(app).await
}

pub async fn token(app: &AppHandle) -> Result<String, PushError> {
	unsupported::token(app).await
}

pub async fn delete_token(app: &AppHandle) -> Result<(), PushError> {
	unsupported::delete_token(app).await
}

pub async fn notifications_enabled(app: &AppHandle) -> Result<bool, PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => Ok(direct::notifications_enabled(app)),
		Some(IosDelivery::Helper) | None => {
			unsupported::notifications_enabled(app).await
		}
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
		Some(IosDelivery::Helper) | None => {
			unsupported::set_notifications_enabled(app, enabled).await
		}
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
		Some(IosDelivery::Helper) | None => {
			unsupported::open_notification_settings(app).await
		}
	}
}

pub async fn dismiss_conversation(
	app: &AppHandle,
	conversation_id: String,
	message_id: Option<String>,
) -> Result<(), PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => {
			direct::dismiss_conversation(&conversation_id);
			Ok(())
		}
		Some(IosDelivery::Helper) | None => {
			unsupported::dismiss_conversation(app, conversation_id, message_id)
				.await
		}
	}
}

pub async fn shown_conversations(
	app: &AppHandle,
) -> Result<Vec<String>, PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => Ok(direct::shown_conversations().await),
		Some(IosDelivery::Helper) | None => {
			unsupported::shown_conversations(app).await
		}
	}
}

pub async fn mode(app: &AppHandle) -> Result<PushMode, PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => Ok(direct::mode(app)),
		Some(IosDelivery::Helper) | None => unsupported::mode(app).await,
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
		Some(IosDelivery::Helper) | None => {
			unsupported::set_mode(app, mode).await
		}
	}
}

pub async fn fast_source(
	app: &AppHandle,
) -> Result<Option<FastSource>, PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => Ok(direct::fast_source(app)),
		Some(IosDelivery::Helper) | None => unsupported::fast_source(app).await,
	}
}

pub async fn set_fast_source(
	app: &AppHandle,
	source: FastSource,
) -> Result<(), PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => direct::set_fast_source(app, source),
		Some(IosDelivery::Helper) | None => {
			unsupported::set_fast_source(app, source).await
		}
	}
}

pub async fn play_services(app: &AppHandle) -> Result<bool, PushError> {
	unsupported::play_services(app).await
}

pub async fn relay_enable(
	app: &AppHandle,
	profile_id: String,
) -> Result<(), PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => {
			direct::relay_enable(app, profile_id).await
		}
		Some(IosDelivery::Helper) | None => {
			unsupported::relay_enable(app, profile_id).await
		}
	}
}

pub async fn relay_register(app: &AppHandle) -> Result<(), PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => direct::relay_register(app).await,
		Some(IosDelivery::Helper) | None => {
			unsupported::relay_register(app).await
		}
	}
}

pub async fn relay_unregister(app: &AppHandle) -> Result<(), PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => direct::relay_unregister(app).await,
		Some(IosDelivery::Helper) | None => {
			unsupported::relay_unregister(app).await
		}
	}
}

pub async fn relay_cancel(app: &AppHandle) -> Result<(), PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => {
			direct::relay_cancel(app);
			Ok(())
		}
		Some(IosDelivery::Helper) | None => {
			unsupported::relay_cancel(app).await
		}
	}
}

pub async fn relay_forget(app: &AppHandle) -> Result<(), PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => direct::relay_forget(app).await,
		Some(IosDelivery::Helper) | None => {
			unsupported::relay_forget(app).await
		}
	}
}

pub async fn relay_drop_orphans(app: &AppHandle) -> Result<(), PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => direct::relay_drop_orphans(app).await,
		Some(IosDelivery::Helper) | None => {
			unsupported::relay_drop_orphans(app).await
		}
	}
}

pub async fn relay_status(app: &AppHandle) -> Result<RelayStatus, PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => Ok(direct::relay_status(app).await),
		Some(IosDelivery::Helper) | None => {
			unsupported::relay_status(app).await
		}
	}
}

pub async fn relay_maintain(app: &AppHandle) -> Result<RelayStatus, PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => Ok(direct::relay_maintain(app).await),
		Some(IosDelivery::Helper) | None => {
			unsupported::relay_maintain(app).await
		}
	}
}

pub async fn categories(
	app: &AppHandle,
) -> Result<Vec<PushCategory>, PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => direct::categories(app),
		Some(IosDelivery::Helper) | None => unsupported::categories(app).await,
	}
}

pub async fn set_category(
	app: &AppHandle,
	category: String,
	enabled: bool,
) -> Result<(), PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => {
			direct::set_category(app, &category, enabled)
		}
		Some(IosDelivery::Helper) | None => {
			unsupported::set_category(app, category, enabled).await
		}
	}
}

pub async fn open_category_settings(
	app: &AppHandle,
	category: String,
) -> Result<(), PushError> {
	unsupported::open_category_settings(app, category).await
}

pub async fn notification_permission(
	app: &AppHandle,
) -> Result<NotificationPermission, PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => direct::notification_permission().await,
		Some(IosDelivery::Helper) | None => {
			unsupported::notification_permission(app).await
		}
	}
}

pub async fn request_notification_permission(
	app: &AppHandle,
) -> Result<NotificationPermission, PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => {
			direct::request_notification_permission().await
		}
		Some(IosDelivery::Helper) | None => {
			unsupported::request_notification_permission(app).await
		}
	}
}

pub async fn notify(
	app: &AppHandle,
	announcement: Announcement,
) -> Result<(), PushError> {
	unsupported::notify(app, announcement).await
}

pub async fn take_deeplink(
	app: &AppHandle,
) -> Result<Option<String>, PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => Ok(direct::take_deeplink()),
		Some(IosDelivery::Helper) | None => {
			unsupported::take_deeplink(app).await
		}
	}
}

pub async fn deeplink_pending(app: &AppHandle) -> Result<bool, PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => Ok(direct::deeplink_pending()),
		Some(IosDelivery::Helper) | None => {
			unsupported::deeplink_pending(app).await
		}
	}
}

pub fn watch(
	app: &AppHandle,
	on_event: Channel<PushSignal>,
) -> Result<(), PushError> {
	match this_build() {
		Some(IosDelivery::Direct) => {
			direct::watch(on_event);
			Ok(())
		}
		Some(IosDelivery::Helper) | None => unsupported::watch(app, on_event),
	}
}

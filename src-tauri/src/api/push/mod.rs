#[cfg(target_os = "android")]
mod android;
mod announcement;
pub mod delivery;
#[cfg(desktop)]
mod desktop;
#[cfg(any(target_os = "ios", test))]
pub(crate) mod direct;
mod error;
pub mod helper;
#[cfg(target_os = "ios")]
pub mod ios;
#[cfg(target_os = "ios")]
mod ios_backend;
#[cfg(test)]
mod pins;
#[cfg(any(target_os = "ios", test))]
mod taps;
#[cfg(any(mobile, test))]
pub(crate) mod token_calls;

#[cfg(target_os = "android")]
use android as backend;
pub use announcement::{Announcement, Category};
pub use backend::plugin;
#[cfg(desktop)]
use desktop as backend;
pub use error::PushError;
#[cfg(target_os = "ios")]
use ios_backend as backend;

use std::time::Duration;

use relay_protocol::is_registrable_token;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime};

use crate::error::AppError;
use crate::push_server::{links, PushServerLinks, PUSH_SERVER};
use crate::state::AppState;

pub async fn release_account<R: Runtime>(
	app: &tauri::AppHandle<R>,
	ended: Option<&str>,
	deadline: tokio::time::Instant,
) -> helper::AccountRelease {
	#[cfg(target_os = "ios")]
	if let Some(app) = (app as &dyn std::any::Any).downcast_ref::<AppHandle>() {
		direct::release_account(app, ended, deadline).await;
	}
	helper::release_account(app, ended, deadline).await
}

#[cfg(test)]
static GRINDR_LANE_USERS: tokio::sync::Mutex<()> =
	tokio::sync::Mutex::const_new(());

#[cfg(test)]
pub(crate) async fn alone_in_the_grindr_lane(
) -> tokio::sync::MutexGuard<'static, ()> {
	GRINDR_LANE_USERS.lock().await
}

const MINT_ATTEMPTS: usize = 3;
const MINT_RETRY: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PushToken {
	pub token: String,
	pub vendor_provided_identifier: String,
}

impl PushToken {
	fn of(token: &str) -> Result<Self, PushError> {
		let (identifier, _) = token
			.split_once(':')
			.filter(|_| is_registrable_token(token))
			.ok_or(PushError::MalformedToken)?;
		Ok(Self {
			token: token.to_owned(),
			vendor_provided_identifier: identifier.to_owned(),
		})
	}
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushCategory {
	pub category: String,
	pub enabled: bool,
	pub system_blocked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NotificationPermissionState {
	Granted,
	Prompt,
	PromptWithRationale,
	#[serde(other)]
	Denied,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationPermission {
	pub granted: bool,
	pub state: NotificationPermissionState,
}

#[cfg_attr(target_os = "android", allow(dead_code))]
impl NotificationPermission {
	const fn settled(granted: bool) -> Self {
		Self {
			granted,
			state: if granted {
				NotificationPermissionState::Granted
			} else {
				NotificationPermissionState::Denied
			},
		}
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PushMode {
	Fast,
	Slow,
}

#[cfg(test)]
impl PushMode {
	pub fn wire(self) -> String {
		serde_json::to_value(self)
			.unwrap()
			.as_str()
			.unwrap()
			.to_owned()
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FastSource {
	Addon,
	Relay,
}

#[cfg(test)]
impl FastSource {
	pub const ALL: [Self; 2] = [Self::Addon, Self::Relay];

	pub fn wire(self) -> String {
		serde_json::to_value(self)
			.unwrap()
			.as_str()
			.unwrap()
			.to_owned()
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RelayBreak {
	EndpointChanged,
	Unregistered,
	DistributorGone,
	RelayKeyChanged,
	AccountChanged,
	RecordGone,
	CredentialRejected,
}

#[cfg(test)]
impl RelayBreak {
	pub const ALL: [Self; 7] = [
		Self::EndpointChanged,
		Self::Unregistered,
		Self::DistributorGone,
		Self::RelayKeyChanged,
		Self::AccountChanged,
		Self::RecordGone,
		Self::CredentialRejected,
	];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RelayStop {
	Unverified,
	Outdated,
	ServerChanged,
}

#[cfg(test)]
impl RelayStop {
	pub const ALL: [Self; 3] =
		[Self::Unverified, Self::Outdated, Self::ServerChanged];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayStatus {
	pub paired: bool,
	pub broken: Option<RelayBreak>,
	#[serde(default)]
	pub stopped: Option<RelayStop>,
}

impl RelayStatus {
	pub const UNPAIRED: Self = Self {
		paired: false,
		broken: None,
		stopped: None,
	};
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RelaySetupStage {
	CheckingServer,
	WaitingForDistributor,
	SendingProof,
	WaitingForProof,
	WaitingForToken,
}

#[cfg(test)]
impl RelaySetupStage {
	pub const ALL: [Self; 5] = [
		Self::CheckingServer,
		Self::WaitingForDistributor,
		Self::SendingProof,
		Self::WaitingForProof,
		Self::WaitingForToken,
	];
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PushSignal {
	pub deeplink_pending: bool,
	pub token_changed: bool,
	pub setup_stage: Option<RelaySetupStage>,
}

#[tauri::command]
pub async fn push_addon_ready(app: AppHandle) -> Result<(), AppError> {
	Ok(backend::addon_ready(&app).await?)
}

#[tauri::command]
pub async fn push_token(app: AppHandle) -> Result<PushToken, AppError> {
	for attempt in 1..MINT_ATTEMPTS {
		match backend::token(&app).await {
			Ok(token) => return Ok(PushToken::of(&token)?),
			Err(error) if error.is_transient() => {
				tracing::warn!("[push] mint attempt {attempt} failed: {error}");
				tokio::time::sleep(MINT_RETRY).await;
			}
			Err(error) => return Err(error.into()),
		}
	}
	Ok(PushToken::of(&backend::token(&app).await?)?)
}

#[tauri::command]
pub async fn push_delete_token(app: AppHandle) -> Result<(), AppError> {
	Ok(backend::delete_token(&app).await?)
}

#[tauri::command]
pub async fn push_notifications_enabled(
	app: AppHandle,
) -> Result<bool, AppError> {
	Ok(backend::notifications_enabled(&app).await?)
}

#[tauri::command]
pub async fn push_set_notifications_enabled(
	app: AppHandle,
	enabled: bool,
) -> Result<(), AppError> {
	Ok(backend::set_notifications_enabled(&app, enabled).await?)
}

#[tauri::command]
pub async fn push_dismiss_conversation(
	app: AppHandle,
	conversation_id: String,
	message_id: Option<String>,
) -> Result<(), AppError> {
	Ok(
		backend::dismiss_conversation(&app, conversation_id, message_id)
			.await?,
	)
}

#[tauri::command]
pub async fn push_shown_conversations(
	app: AppHandle,
) -> Result<Vec<String>, AppError> {
	Ok(backend::shown_conversations(&app).await?)
}

#[tauri::command]
pub async fn push_open_notification_settings(
	app: AppHandle,
) -> Result<(), AppError> {
	Ok(backend::open_notification_settings(&app).await?)
}

#[tauri::command]
pub async fn push_mode(app: AppHandle) -> Result<PushMode, AppError> {
	Ok(backend::mode(&app).await?)
}

#[tauri::command]
pub async fn push_set_mode(
	app: AppHandle,
	mode: PushMode,
) -> Result<(), AppError> {
	Ok(backend::set_mode(&app, mode).await?)
}

#[tauri::command]
pub async fn push_fast_source(
	app: AppHandle,
) -> Result<Option<FastSource>, AppError> {
	Ok(backend::fast_source(&app).await?)
}

#[tauri::command]
pub async fn push_set_fast_source(
	app: AppHandle,
	source: FastSource,
) -> Result<(), AppError> {
	Ok(backend::set_fast_source(&app, source).await?)
}

#[tauri::command]
pub async fn push_play_services(app: AppHandle) -> Result<bool, AppError> {
	Ok(backend::play_services(&app).await?)
}

#[tauri::command]
pub fn push_ios_delivery() -> Option<delivery::IosDelivery> {
	#[cfg(target_os = "ios")]
	return delivery::this_build();
	#[cfg(any(target_os = "android", desktop))]
	return None;
}

#[tauri::command]
pub fn push_server() -> PushServerLinks {
	links(&PUSH_SERVER)
}

#[tauri::command]
pub async fn push_relay_enable(
	app: AppHandle,
	state: tauri::State<'_, AppState>,
) -> Result<(), AppError> {
	let profile_id = signed_in_profile(state.client()?)?;
	Ok(backend::relay_enable(&app, profile_id).await?)
}

#[tauri::command]
pub async fn push_relay_register(app: AppHandle) -> Result<(), AppError> {
	Ok(backend::relay_register(&app).await?)
}

#[tauri::command]
pub async fn push_relay_unregister(app: AppHandle) -> Result<(), AppError> {
	Ok(backend::relay_unregister(&app).await?)
}

#[tauri::command]
pub async fn push_relay_cancel(app: AppHandle) -> Result<(), AppError> {
	Ok(backend::relay_cancel(&app).await?)
}

#[tauri::command]
pub async fn push_relay_forget(app: AppHandle) -> Result<(), AppError> {
	Ok(backend::relay_forget(&app).await?)
}

#[tauri::command]
pub async fn push_relay_drop_orphans(app: AppHandle) -> Result<(), AppError> {
	Ok(backend::relay_drop_orphans(&app).await?)
}

#[tauri::command]
pub async fn push_relay_status(
	app: AppHandle,
) -> Result<RelayStatus, AppError> {
	Ok(backend::relay_status(&app).await?)
}

#[tauri::command]
pub async fn push_relay_maintain(
	app: AppHandle,
) -> Result<RelayStatus, AppError> {
	Ok(backend::relay_maintain(&app).await?)
}

#[tauri::command]
pub async fn push_categories(
	app: AppHandle,
) -> Result<Vec<PushCategory>, AppError> {
	Ok(backend::categories(&app).await?)
}

#[tauri::command]
pub async fn push_set_category(
	app: AppHandle,
	category: String,
	enabled: bool,
) -> Result<(), AppError> {
	Ok(backend::set_category(&app, category, enabled).await?)
}

#[tauri::command]
pub async fn push_open_category_settings(
	app: AppHandle,
	category: String,
) -> Result<(), AppError> {
	Ok(backend::open_category_settings(&app, category).await?)
}

#[tauri::command]
pub async fn push_notification_permission(
	app: AppHandle,
) -> Result<NotificationPermission, AppError> {
	Ok(backend::notification_permission(&app).await?)
}

#[tauri::command]
pub async fn push_request_notification_permission(
	app: AppHandle,
) -> Result<NotificationPermission, AppError> {
	Ok(backend::request_notification_permission(&app).await?)
}

#[tauri::command]
pub async fn push_notify(
	app: AppHandle,
	announcement: Announcement,
) -> Result<(), AppError> {
	Ok(backend::notify(&app, announcement).await?)
}

#[tauri::command]
pub async fn push_take_deeplink(
	app: AppHandle,
) -> Result<Option<String>, AppError> {
	Ok(backend::take_deeplink(&app).await?)
}

#[tauri::command]
pub async fn push_deeplink_pending(app: AppHandle) -> Result<bool, AppError> {
	Ok(backend::deeplink_pending(&app).await?)
}

#[tauri::command]
pub fn push_watch(
	app: AppHandle,
	on_event: tauri::ipc::Channel<PushSignal>,
) -> Result<(), AppError> {
	Ok(backend::watch(&app, on_event)?)
}

fn signed_in_profile(
	client: &grindr::GrindrClient,
) -> Result<String, AppError> {
	let profile_id = client
		.session_receiver()
		.borrow()
		.as_ref()
		.and_then(|session| session.credentials.profile_id.clone())
		.filter(|profile_id| !profile_id.is_empty());
	profile_id.ok_or(AppError::NotSignedIn)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_vendor_identifier_is_the_firebase_installation_id_before_the_colon()
	{
		let token = "fEJ0SZYSQm-bC1Zq:APA91bHqR-3xY_0";
		assert_eq!(
			PushToken::of(token),
			Ok(PushToken {
				vendor_provided_identifier: "fEJ0SZYSQm-bC1Zq".to_owned(),
				token: token.to_owned(),
			})
		);
	}

	#[test]
	fn a_token_that_is_not_a_grindr_registration_pair_is_malformed() {
		for token in [
			"",
			"APA91bHqR3xY0",
			":APA91bHqR3xY0",
			"fEJ0SZYSQm:",
			"fEJ0SZYS Qm:APA91b",
			"fEJ0SZYSQm:APA91b\n",
			"fEJ0SZYSQm:APA91bé",
		] {
			assert_eq!(
				PushToken::of(token),
				Err(PushError::MalformedToken),
				"{token:?} was accepted"
			);
		}
	}

	#[test]
	fn a_token_keeps_every_colon_after_the_first_one() {
		let split = PushToken::of("fid:APA91b:extra").unwrap();
		assert_eq!(split.vendor_provided_identifier, "fid");
		assert_eq!(split.token, "fid:APA91b:extra");
	}

	fn decoded<T: serde::de::DeserializeOwned>(wire: &str) -> T {
		serde_json::from_value(serde_json::json!(wire)).unwrap()
	}

	#[test]
	fn every_mode_survives_the_trip_to_the_frontend_and_back() {
		for (mode, wire) in [(PushMode::Slow, "slow"), (PushMode::Fast, "fast")]
		{
			assert_eq!(serde_json::to_value(mode).unwrap(), wire);
			assert_eq!(decoded::<PushMode>(wire), mode);
		}
	}

	#[test]
	fn a_mode_open_grind_does_not_know_is_refused_rather_than_guessed() {
		for wire in ["", "off", "FAST", "instant"] {
			assert!(
				serde_json::from_value::<PushMode>(serde_json::json!(wire))
					.is_err(),
				"{wire:?} was accepted as a mode"
			);
		}
	}

	#[test]
	fn every_fast_source_survives_the_trip_to_the_frontend_and_back() {
		for (source, wire) in
			[(FastSource::Addon, "addon"), (FastSource::Relay, "relay")]
		{
			assert_eq!(serde_json::to_value(source).unwrap(), wire);
			assert_eq!(decoded::<FastSource>(wire), source);
		}
	}

	#[test]
	fn a_fast_source_open_grind_does_not_know_is_refused_rather_than_guessed() {
		for wire in ["", "fcm", "Addon", "RELAY", "unifiedpush"] {
			assert!(
				serde_json::from_value::<FastSource>(serde_json::json!(wire))
					.is_err(),
				"{wire:?} was accepted as a fast source"
			);
		}
	}

	#[test]
	fn the_relay_answers_decode_whole() {
		assert_eq!(
			serde_json::from_value::<RelayStatus>(
				serde_json::json!({ "paired": true, "broken": null })
			)
			.unwrap(),
			RelayStatus {
				paired: true,
				broken: None,
				stopped: None,
			}
		);
		for (wire, stopped) in [
			("unverified", RelayStop::Unverified),
			("outdated", RelayStop::Outdated),
			("server-changed", RelayStop::ServerChanged),
		] {
			assert_eq!(
				serde_json::from_value::<RelayStatus>(serde_json::json!({
					"paired": false,
					"broken": "endpoint-changed",
					"stopped": wire,
				}))
				.unwrap(),
				RelayStatus {
					paired: false,
					broken: Some(RelayBreak::EndpointChanged),
					stopped: Some(stopped),
				}
			);
		}
	}

	#[test]
	fn every_permission_state_survives_the_trip_to_the_frontend_and_back() {
		for (state, wire) in [
			(NotificationPermissionState::Granted, "granted"),
			(NotificationPermissionState::Denied, "denied"),
			(NotificationPermissionState::Prompt, "prompt"),
			(
				NotificationPermissionState::PromptWithRationale,
				"prompt-with-rationale",
			),
		] {
			assert_eq!(serde_json::to_value(state).unwrap(), wire);
			assert_eq!(decoded::<NotificationPermissionState>(wire), state);
		}
	}

	#[test]
	fn a_permission_state_android_invents_later_counts_as_denied() {
		for wire in ["", "GRANTED", "ask", "prompt_with_rationale"] {
			assert_eq!(
				decoded::<NotificationPermissionState>(wire),
				NotificationPermissionState::Denied
			);
		}
	}

	#[test]
	fn the_plugin_permission_answer_decodes_whole() {
		let permission: NotificationPermission = serde_json::from_value(
			serde_json::json!({ "granted": false, "state": "prompt-with-rationale" }),
		)
		.unwrap();
		assert_eq!(
			permission,
			NotificationPermission {
				granted: false,
				state: NotificationPermissionState::PromptWithRationale,
			}
		);
	}
}

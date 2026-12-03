#[cfg(any(target_os = "ios", test))]
mod app_store;
#[cfg(any(target_os = "ios", test))]
mod finish;
#[cfg(any(target_os = "ios", test))]
mod flow;
#[cfg(target_os = "ios")]
pub(super) mod ios;
#[cfg(any(
	target_os = "android",
	target_os = "linux",
	target_os = "macos",
	target_os = "windows"
))]
mod not_applicable;
#[cfg(any(target_os = "ios", test))]
mod relay;
#[cfg(any(target_os = "ios", test))]
mod rules;
#[cfg(test)]
mod test_support;
#[cfg(any(target_os = "ios", test))]
pub(super) mod tokens;

#[cfg(target_os = "ios")]
use ios as backend;
#[cfg(target_os = "ios")]
pub use ios::{install, register_refresh};
#[cfg(any(
	target_os = "android",
	target_os = "linux",
	target_os = "macos",
	target_os = "windows"
))]
use not_applicable as backend;

use serde::Serialize;
use tauri::{AppHandle, Runtime};
use tokio::time::Instant;

use crate::error::AppError;

pub const STATE_EVENT: &str = "push-helper-state";
pub const STOPPED_EVENT: &str = "push-helper-stopped";
pub const OUTDATED_EVENT: &str = "push-helper-outdated";
pub const DAMAGED_EVENT: &str = "push-helper-damaged";
pub const MISSING_EVENT: &str = "push-helper-missing";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HelperState {
	NotApplicable,
	Unavailable,
	NotInstalled,
	Off,
	Pairing,
	Paired,
	PairAgain,
	Missing,
	Stopped,
	Outdated,
	Damaged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct HelperStatePayload {
	pub state: HelperState,
}

impl From<HelperState> for HelperStatePayload {
	fn from(state: HelperState) -> HelperStatePayload {
		HelperStatePayload { state }
	}
}

pub use backend::AccountRelease;
#[cfg(test)]
pub(crate) use test_support::Releases;

pub async fn release_account<R: Runtime>(
	app: &AppHandle<R>,
	ended: Option<&str>,
	deadline: Instant,
) -> AccountRelease {
	#[cfg(test)]
	if let Some(releases) = tauri::Manager::try_state::<Releases>(app) {
		releases.note(ended, deadline);
	}
	backend::release_account(app, ended, deadline).await
}

#[tauri::command]
pub async fn push_helper_state(app: AppHandle) -> HelperStatePayload {
	backend::state(&app).await.into()
}

#[tauri::command]
pub async fn push_helper_turn_on(
	app: AppHandle,
) -> Result<HelperStatePayload, AppError> {
	Ok(backend::turn_on(&app).await?.into())
}

#[tauri::command]
pub async fn push_helper_cancel(
	app: AppHandle,
) -> Result<HelperStatePayload, AppError> {
	Ok(backend::cancel(&app).await?.into())
}

#[tauri::command]
pub async fn push_helper_turn_off(
	app: AppHandle,
) -> Result<HelperStatePayload, AppError> {
	Ok(backend::turn_off(&app).await?.into())
}

#[cfg(test)]
mod tests {
	use serde_json::json;

	use super::*;

	#[test]
	fn every_state_reaches_the_frontend_by_its_camel_case_name() {
		for (state, wire) in [
			(HelperState::NotApplicable, "notApplicable"),
			(HelperState::Unavailable, "unavailable"),
			(HelperState::NotInstalled, "notInstalled"),
			(HelperState::Off, "off"),
			(HelperState::Pairing, "pairing"),
			(HelperState::Paired, "paired"),
			(HelperState::PairAgain, "pairAgain"),
			(HelperState::Missing, "missing"),
			(HelperState::Stopped, "stopped"),
			(HelperState::Outdated, "outdated"),
			(HelperState::Damaged, "damaged"),
		] {
			assert_eq!(
				serde_json::to_value(HelperStatePayload::from(state)).unwrap(),
				json!({ "state": wire })
			);
		}
	}

	#[test]
	fn the_events_carry_the_names_the_frontend_listens_for() {
		assert_eq!(STATE_EVENT, "push-helper-state");
		assert_eq!(STOPPED_EVENT, "push-helper-stopped");
		assert_eq!(OUTDATED_EVENT, "push-helper-outdated");
		assert_eq!(DAMAGED_EVENT, "push-helper-damaged");
		assert_eq!(MISSING_EVENT, "push-helper-missing");
	}
}

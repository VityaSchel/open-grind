use tauri::{AppHandle, Runtime};
use tokio::time::Instant;

use super::HelperState;
use crate::error::AppError;

#[must_use = "dropping this ends the release before the session is forgotten"]
pub struct AccountRelease;

pub async fn release_account<R: Runtime>(
	_app: &AppHandle<R>,
	_ended: Option<&str>,
	_deadline: Instant,
) -> AccountRelease {
	AccountRelease
}

pub async fn state(_app: &AppHandle) -> HelperState {
	HelperState::NotApplicable
}

pub async fn turn_on(_app: &AppHandle) -> Result<HelperState, AppError> {
	Ok(HelperState::NotApplicable)
}

pub async fn cancel(_app: &AppHandle) -> Result<HelperState, AppError> {
	Ok(HelperState::NotApplicable)
}

pub async fn turn_off(_app: &AppHandle) -> Result<HelperState, AppError> {
	Ok(HelperState::NotApplicable)
}

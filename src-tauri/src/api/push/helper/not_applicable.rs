use tauri::AppHandle;

use super::HelperState;
use crate::error::AppError;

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

use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;

use crate::error::AppError;

const MICROPHONE_PANE: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone";

#[tauri::command]
pub async fn open_microphone_settings(app: AppHandle) -> Result<(), AppError> {
	app.opener()
		.open_url(MICROPHONE_PANE, None::<&str>)
		.map_err(|error| {
			AppError::Http(format!(
				"Could not open the microphone settings: {error}"
			))
		})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_microphone_pane_is_named_as_every_macos_since_11_knows_it() {
		assert_eq!(
			MICROPHONE_PANE,
			"x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
		);
	}
}

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::api::update::error::UpdateError;

// Windows shows this file's name when it blocks or questions the unsigned installer
pub fn install(payload: &Path, release_name: &str) -> Result<(), UpdateError> {
	let runnable = payload.with_file_name(release_name);
	fs::copy(payload, &runnable)?;
	// Under /S the installer kills the running app itself instead of prompting,
	// /UPDATE skips the WebView2 and uninstall-first steps, /R relaunches it:
	// https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-bundler/src/bundle/windows/templates/utils.nsh
	Command::new(&runnable)
		.args(["/S", "/UPDATE", "/R"])
		.spawn()
		.map_err(|e| UpdateError::Install(e.to_string()))?;
	Ok(())
}

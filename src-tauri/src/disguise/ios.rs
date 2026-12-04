use std::cell::Cell;

use block2::RcBlock;
use objc2_foundation::{NSError, NSString};
use objc2_ui_kit::UIApplication;
use tauri::AppHandle;
use tokio::sync::oneshot;

use super::{preset, DisguiseError, ORIGINAL};
use crate::uikit::on_main_thread;

const TAG: &str = "disguise";
const UNANSWERED: &str = "iOS never answered the icon change";

pub(super) struct Icons {
	pub supported: bool,
	pub current: String,
}

fn shown_preset(alternate: Option<String>) -> String {
	alternate
		.as_deref()
		.and_then(preset)
		.map_or(ORIGINAL, |preset| preset.id.as_str())
		.to_owned()
}

pub(super) async fn current(app: &AppHandle) -> Result<Icons, DisguiseError> {
	let (answer, answered) = oneshot::channel();
	on_main_thread(app, TAG, move |mtm| {
		let application = UIApplication::sharedApplication(mtm);
		let _ = answer.send(Icons {
			supported: application.supportsAlternateIcons(),
			current: shown_preset(
				application.alternateIconName().map(|name| name.to_string()),
			),
		});
	});
	answered.await.map_err(|_| DisguiseError::new(UNANSWERED))
}

pub(super) async fn select(
	app: &AppHandle,
	id: &str,
) -> Result<(), DisguiseError> {
	let alternate = preset(id).map(|preset| preset.id.as_str());
	let (answer, answered) = oneshot::channel::<Result<(), String>>();
	on_main_thread(app, TAG, move |mtm| {
		let alternate = alternate.map(NSString::from_str);
		let answer = Cell::new(Some(answer));
		let changed = RcBlock::new(move |error: *mut NSError| {
			let outcome = match unsafe { error.as_ref() } {
				Some(error) => Err(error.localizedDescription().to_string()),
				None => Ok(()),
			};
			if let Some(answer) = answer.take() {
				let _ = answer.send(outcome);
			}
		});
		UIApplication::sharedApplication(mtm)
			.setAlternateIconName_completionHandler(
				alternate.as_deref(),
				Some(&changed),
			);
	});
	answered
		.await
		.unwrap_or_else(|_| Err(UNANSWERED.to_owned()))
		.map_err(DisguiseError::Failed)
}

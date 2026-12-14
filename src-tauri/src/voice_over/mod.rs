#[cfg(target_os = "ios")]
pub mod ios;

pub fn status_script(running: bool) -> String {
	format!("window.__iosVoiceOver?.({running})")
}

#[cfg(test)]
mod tests {
	use super::*;

	const APP_TYPES: &str = include_str!("../../../src/app.d.ts");
	const SCREEN_READER: &str =
		include_str!("../../../src/lib/platform/screen-reader.svelte.ts");
	const ANDROID_ACTIVITY: &str = include_str!(
		"../../gen/android/app/src/main/java/org/opengrind/AppActivity.kt"
	);

	#[test]
	fn the_status_is_a_bare_boolean_for_the_hook_the_page_installs() {
		assert_eq!(status_script(true), "window.__iosVoiceOver?.(true)");
		assert_eq!(status_script(false), "window.__iosVoiceOver?.(false)");
		assert!(
			APP_TYPES.contains("__iosVoiceOver?: (running: boolean) => void;")
		);
		assert!(SCREEN_READER.contains("window.__iosVoiceOver ="));
	}

	#[test]
	fn android_and_the_page_agree_on_the_talkback_names() {
		for name in ["__AndroidTalkBack", "__AndroidOnTalkBackChange?.("] {
			assert!(ANDROID_ACTIVITY.contains(name), "{name}");
		}
		for name in [
			"window.__AndroidTalkBack?.running()",
			"window.__AndroidOnTalkBackChange =",
		] {
			assert!(SCREEN_READER.contains(name), "{name}");
		}
	}
}

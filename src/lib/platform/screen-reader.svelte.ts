import { invoke } from "@tauri-apps/api/core";

import { currentPlatform } from "#lib/platform/os.ts";

let running = $state(false);

export function screenReaderRunning(): boolean {
	return running;
}

function watchVoiceOver(): void {
	let pushed = false;
	window.__iosVoiceOver = (on) => {
		pushed = true;
		running = on;
	};
	invoke<boolean>("voice_over_running").then(
		(on) => {
			if (!pushed) running = on === true;
		},
		(error: unknown) => {
			console.error("Failed to read whether VoiceOver is running", error);
		},
	);
}

function watchTalkBack(): void {
	window.__AndroidOnTalkBackChange = (on) => {
		running = on;
	};
	running = window.__AndroidTalkBack?.running() === true;
}

export function installScreenReaderWatch(): void {
	switch (currentPlatform()) {
		case "ios":
			watchVoiceOver();
			return;
		case "android":
			watchTalkBack();
			return;
		case "linux":
		case "macos":
		case "windows":
			return;
	}
}

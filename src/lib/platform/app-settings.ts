import { invoke } from "@tauri-apps/api/core";

import { currentPlatform } from "#lib/platform/os.ts";

export function canOpenAppSettings(): boolean {
	switch (currentPlatform()) {
		case "android":
		case "ios":
			return true;
		case "linux":
		case "macos":
		case "windows":
			return false;
	}
}

export function openAppSettings(): void {
	if (!canOpenAppSettings()) return;
	void invoke("open_app_settings").catch(console.error);
}

export function microphoneSettings(): (() => void) | null {
	switch (currentPlatform()) {
		case "android":
		case "ios":
			return openAppSettings;
		case "macos":
			return openMacMicrophoneSettings;
		case "linux":
		case "windows":
			return null;
	}
}

function openMacMicrophoneSettings(): void {
	void invoke("open_microphone_settings").catch(console.error);
}

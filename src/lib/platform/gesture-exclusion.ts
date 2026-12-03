import { autoUpdate } from "@floating-ui/dom";
import { invoke } from "@tauri-apps/api/core";

import { currentPlatform } from "#lib/platform/os.ts";

type ExcludedRect = { x: number; y: number; width: number; height: number };

let excluded: Element | null = null;

function exclude(rect: ExcludedRect | null): void {
	invoke("voice_exclude_gesture", { rect }).catch((error: unknown) => {
		console.error("Failed to exclude the system gestures", error);
	});
}

function excludeOnAndroid(element: Element): () => void {
	let sent: ExcludedRect | null = null;
	excluded = element;
	const stopFollowing = autoUpdate(element, null, () => {
		const { x, y, width, height } = element.getBoundingClientRect();
		const unmoved =
			sent?.x === x &&
			sent.y === y &&
			sent.width === width &&
			sent.height === height;
		if (unmoved || excluded !== element) return;
		sent = { x, y, width, height };
		exclude(sent);
	});
	return () => {
		stopFollowing();
		if (excluded !== element) return;
		excluded = null;
		exclude(null);
	};
}

export function excludeFromSystemGestures(element: Element): () => void {
	switch (currentPlatform()) {
		case "android":
			return excludeOnAndroid(element);
		case "ios":
		case "linux":
		case "macos":
		case "windows":
			return () => {};
	}
}

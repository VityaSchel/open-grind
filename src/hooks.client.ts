import type { ClientInit, HandleClientError } from "@sveltejs/kit/hooks";

import { appLifecycle } from "#lib/api/app-lifecycle.svelte.ts";
import { startLanguage } from "#lib/platform/app-language.ts";
import { currentPlatform } from "#lib/platform/os.ts";
import { startRegionalSettings } from "#lib/platform/regional-settings.ts";
import { cancelVoice } from "#lib/platform/voice-recorder.ts";
import { ws } from "#lib/ws.svelte.ts";

export const init: ClientInit = async () => {
	if (__SCREENSHOTS__) {
		const { installScreenshotHooks } =
			await import("#lib/demo/screenshot-hooks.ts");
		installScreenshotHooks();
	}
	void cancelVoice(null).catch(console.error);
	ws.connect();
	appLifecycle.start();
	await Promise.all([startRegionalSettings(), startLanguage()]);
	switch (currentPlatform()) {
		case "macos":
			void import("#lib/platform/app-menu.ts")
				.then(({ startAppMenu }) => startAppMenu())
				.catch(console.error);
			break;
		case "android":
		case "ios":
		case "linux":
		case "windows":
			break;
	}
};

export const handleError: HandleClientError = ({ error, event }) => {
	console.error("Error during request to", event.url.pathname, ":", error);
	if (error instanceof Error) return { type: error.name };
};

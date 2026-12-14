// @vitest-environment jsdom

import { afterEach, describe, expect, it, vi } from "vitest";

import { installScreenReaderWatch } from "#lib/platform/screen-reader.svelte.ts";
import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import {
	BUTTON_REST_HEIGHT,
	mountAtRest,
	TWEEN_MS,
	useRefreshControlHarness,
} from "./refresh-control-test-harness";

const reducedMotion = vi.hoisted(() => ({ current: false }));

vi.mock("svelte/motion", async (importOriginal) => ({
	...(await importOriginal<typeof import("svelte/motion")>()),
	prefersReducedMotion: reducedMotion,
}));

afterEach(() => {
	window.__AndroidOnTalkBackChange?.(false);
	resetPlatform();
	delete window.__AndroidTalkBack;
	delete window.__AndroidOnTalkBackChange;
});

describe("the refresh control on a touch screen", () => {
	useRefreshControlHarness({ reducedMotion, hoverPointer: false });

	it.each(["android", "ios"] as const)(
		"leaves refreshing to a pull on %s without a screen reader",
		async (platform) => {
			runningOn(platform);
			const view = await mountAtRest("top");
			await view.wait(TWEEN_MS);

			expect(view.button()).toBeNull();
			expect(view.contentInset()).toBe("0px");
		},
	);

	it("rests the Refresh button above the list while TalkBack runs", async () => {
		runningOn("android");
		window.__AndroidTalkBack = { running: () => true };
		installScreenReaderWatch();
		const view = await mountAtRest("top");
		await view.wait(TWEEN_MS);

		expect(view.button()?.textContent?.trim()).toBe("Refresh");
		expect(view.contentInset()).toBe(BUTTON_REST_HEIGHT);
	});
});

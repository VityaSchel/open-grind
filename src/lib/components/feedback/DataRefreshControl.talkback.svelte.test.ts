// @vitest-environment jsdom

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { installScreenReaderWatch } from "#lib/platform/screen-reader.svelte.ts";
import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import {
	MIN_REFRESHING_MS,
	mountAtRest,
	TWEEN_MS,
	useRefreshControlHarness,
} from "./refresh-control-test-harness";

const reducedMotion = vi.hoisted(() => ({ current: false }));

vi.mock("svelte/motion", async (importOriginal) => ({
	...(await importOriginal<typeof import("svelte/motion")>()),
	prefersReducedMotion: reducedMotion,
}));

const talkBack = (running: boolean) =>
	window.__AndroidOnTalkBackChange?.(running);

beforeEach(() => {
	runningOn("android");
	window.__AndroidTalkBack = { running: () => false };
	installScreenReaderWatch();
});

afterEach(() => {
	resetPlatform();
	delete window.__AndroidTalkBack;
	delete window.__AndroidOnTalkBackChange;
});

describe("the refresh control on Android", () => {
	useRefreshControlHarness({ reducedMotion });

	it("hides the Refresh button until TalkBack turns on, and hides it again after", async () => {
		const view = await mountAtRest("top");
		expect(view.button()).toBeNull();

		talkBack(true);
		await view.wait(0);
		expect(view.button()).not.toBeNull();

		talkBack(false);
		await view.wait(0);
		await view.wait(TWEEN_MS);
		expect(view.button()).toBeNull();
	});

	it("refreshes from the button and keeps TalkBack on it", async () => {
		talkBack(true);
		const view = await mountAtRest("top");
		const button = view.button()!;

		button.click();
		await view.setUpdating(true);

		expect(view.onrefresh).toHaveBeenCalledOnce();
		expect(view.button()).toBe(button);
		expect(button.getAttribute("aria-busy")).toBe("true");
		expect(view.status()!.textContent).toBe("Refreshing");

		await view.wait(MIN_REFRESHING_MS);
		await view.setUpdating(false);

		expect(view.button()).toBe(button);
		expect(button.hasAttribute("aria-busy")).toBe(false);
		expect(view.status()!.textContent).toBe("Refreshed");
	});
});

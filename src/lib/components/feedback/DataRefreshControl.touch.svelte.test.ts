// @vitest-environment jsdom

import { afterEach, describe, expect, it, vi } from "vitest";

import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import {
	BUTTON_REST_HEIGHT,
	FRAME_MS,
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
	resetPlatform();
});

describe("the refresh control on a touch screen", () => {
	useRefreshControlHarness({ reducedMotion, hoverPointer: false });

	it.each(["android", "ios"] as const)(
		"rests the Refresh button above the list on %s without a screen reader",
		async (platform) => {
			runningOn(platform);
			const view = await mountAtRest("top");
			await view.wait(TWEEN_MS);

			expect(view.button()?.textContent?.trim()).toBe("Refresh");
			expect(view.contentInset()).toBe(BUTTON_REST_HEIGHT);
		},
	);

	it("refreshes from a tap on the resting button", async () => {
		runningOn("android");
		const view = await mountAtRest("top");
		await view.wait(TWEEN_MS);

		view.button()!.click();

		expect(view.onrefresh).toHaveBeenCalledOnce();
	});

	it("still pulls to refresh with the button at rest, and keeps its row", async () => {
		runningOn("android");
		const view = await mountAtRest("top");
		await view.wait(TWEEN_MS);

		await view.dragFingerDown(200);
		expect(view.phase()).toBe("armed");
		expect(view.contentInset()).toBe(BUTTON_REST_HEIGHT);

		await view.liftFinger();
		expect(view.onrefresh).toHaveBeenCalledOnce();
		expect(view.contentInset()).toBe(BUTTON_REST_HEIGHT);
	});

	it("moves the spinner with the finger while the button rests above the list", async () => {
		runningOn("android");
		const view = await mountAtRest("top");
		await view.wait(TWEEN_MS);
		const discY = () =>
			parseFloat(
				(
					view.disc()?.parentElement as HTMLElement
				).style.translate.split(" ")[1] ?? "",
			);

		await view.dragFingerDown(10);
		await view.wait(FRAME_MS * 3);
		const early = discY();
		await view.liftFinger();
		await view.wait(TWEEN_MS * 4);
		await view.dragFingerDown(120);
		await view.wait(FRAME_MS * 3);

		expect(early).toBeLessThan(0);
		expect(discY()).toBeGreaterThan(early + 40);
	});

	it("leaves a short pull unarmed with the button at rest", async () => {
		runningOn("android");
		const view = await mountAtRest("top");
		await view.wait(TWEEN_MS);

		await view.dragFingerDown(12);
		expect(view.phase()).toBe("pulling");

		await view.liftFinger();
		expect(view.onrefresh).not.toHaveBeenCalled();
	});
});

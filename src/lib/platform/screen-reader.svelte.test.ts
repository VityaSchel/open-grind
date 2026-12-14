// @vitest-environment jsdom

import { afterEach, describe, expect, it, vi } from "vitest";

const { invoke } = vi.hoisted(() => ({
	invoke: vi.fn<(command: string) => Promise<unknown>>(),
}));

vi.mock("@tauri-apps/api/core", async (importOriginal) => ({
	...(await importOriginal<typeof import("@tauri-apps/api/core")>()),
	invoke,
}));

import { resetPlatform, runningOn } from "#lib/test/platform.ts";

async function freshWatch() {
	vi.resetModules();
	return import("./screen-reader.svelte");
}

afterEach(() => {
	resetPlatform();
	invoke.mockReset();
	delete window.__iosVoiceOver;
	delete window.__AndroidTalkBack;
	delete window.__AndroidOnTalkBackChange;
});

describe("the screen reader watch", () => {
	it("on iOS starts from what native reports", async () => {
		runningOn("ios");
		invoke.mockResolvedValue(true);
		const { installScreenReaderWatch, screenReaderRunning } =
			await freshWatch();

		installScreenReaderWatch();
		await vi.waitFor(() => expect(screenReaderRunning()).toBe(true));

		expect(invoke).toHaveBeenCalledWith("voice_over_running");
	});

	it("on iOS follows what native pushes when VoiceOver turns on or off", async () => {
		runningOn("ios");
		invoke.mockResolvedValue(false);
		const { installScreenReaderWatch, screenReaderRunning } =
			await freshWatch();
		installScreenReaderWatch();

		window.__iosVoiceOver?.(true);
		expect(screenReaderRunning()).toBe(true);
		window.__iosVoiceOver?.(false);
		expect(screenReaderRunning()).toBe(false);
	});

	it("keeps a push that lands before the starting read answers", async () => {
		runningOn("ios");
		let answer: (running: boolean) => void = () => {};
		invoke.mockReturnValue(
			new Promise((resolve) => {
				answer = resolve;
			}),
		);
		const { installScreenReaderWatch, screenReaderRunning } =
			await freshWatch();
		installScreenReaderWatch();

		window.__iosVoiceOver?.(true);
		answer(false);
		await Promise.resolve();

		expect(screenReaderRunning()).toBe(true);
	});

	it.each([true, false])(
		"on Android starts from what native reports: %s",
		async (talkBackOn) => {
			runningOn("android");
			window.__AndroidTalkBack = { running: () => talkBackOn };
			const { installScreenReaderWatch, screenReaderRunning } =
				await freshWatch();

			installScreenReaderWatch();

			expect(screenReaderRunning()).toBe(talkBackOn);
			expect(invoke).not.toHaveBeenCalled();
		},
	);

	it("on Android follows what native pushes when TalkBack turns on or off", async () => {
		runningOn("android");
		window.__AndroidTalkBack = { running: () => false };
		const { installScreenReaderWatch, screenReaderRunning } =
			await freshWatch();
		installScreenReaderWatch();

		window.__AndroidOnTalkBackChange?.(true);
		expect(screenReaderRunning()).toBe(true);
		window.__AndroidOnTalkBackChange?.(false);
		expect(screenReaderRunning()).toBe(false);
	});

	it.each(["linux", "macos", "windows"] as const)(
		"reads nothing on %s",
		async (platform) => {
			runningOn(platform);
			const { installScreenReaderWatch, screenReaderRunning } =
				await freshWatch();

			installScreenReaderWatch();

			expect(invoke).not.toHaveBeenCalled();
			expect(window.__iosVoiceOver).toBeUndefined();
			expect(screenReaderRunning()).toBe(false);
		},
	);
});

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { invokeMock, toastError } = vi.hoisted(() => ({
	invokeMock: vi.fn<(command: string) => Promise<unknown>>(),
	toastError: vi.fn<(message: string, options: ToastOptions) => void>(),
}));

vi.mock("@tauri-apps/api/core", async (importOriginal) => ({
	...(await importOriginal<typeof import("@tauri-apps/api/core")>()),
	invoke: invokeMock,
}));
vi.mock("svelte-sonner", () => ({ toast: { error: toastError } }));

import { ApiError } from "#lib/api/api-error.ts";
import chat from "#lib/i18n/locales/en/chat.json";
import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import { setVisibility } from "#lib/test/visibility.ts";
import {
	VOICE_MESSAGE_TOAST_ID,
	voiceMessageToasts,
	type VoiceProblem,
} from "./voice-message-toasts";

type ToastOptions = {
	id?: string;
	action?: { label: string; onClick: () => void };
};

const problems = [
	"permissionBlocked",
	"noMicrophone",
	"muted",
	"busy",
	"startFailed",
	"deviceLost",
	"interrupted",
	"silenced",
	"hidden",
	"failed",
] as const satisfies VoiceProblem[];

const { errors } = chat.composer.voiceMessage;

function shownToast() {
	const [message, options] = toastError.mock.lastCall ?? [];
	return { message, ...options };
}

beforeEach(() => {
	invokeMock.mockReset();
	invokeMock.mockResolvedValue(null);
	toastError.mockReset();
	runningOn("macos");
});

afterEach(() => {
	setVisibility("visible");
	resetPlatform();
});

describe.each(problems)("the problem %s", (problem) => {
	it("is explained in a toast the next voice toast replaces", () => {
		voiceMessageToasts.showProblem(problem);
		expect(shownToast()).toMatchObject({
			message: errors[problem],
			id: VOICE_MESSAGE_TOAST_ID,
		});
	});
});

describe("a blocked microphone permission", () => {
	it.each(["android", "ios"] as const)(
		"offers the settings on %s and opens them only when asked",
		(platform) => {
			runningOn(platform);
			voiceMessageToasts.showProblem("permissionBlocked");
			expect(invokeMock).not.toHaveBeenCalled();
			const { action } = shownToast();
			expect(action?.label).toBe(errors.openSettings);
			action?.onClick();
			expect(invokeMock.mock.calls).toEqual([["open_app_settings"]]);
		},
	);

	it("offers the microphone's own settings on a Mac", () => {
		runningOn("macos");
		voiceMessageToasts.showProblem("permissionBlocked");
		expect(invokeMock).not.toHaveBeenCalled();
		const { action } = shownToast();
		expect(action?.label).toBe(errors.openSettings);
		action?.onClick();
		expect(invokeMock.mock.calls).toEqual([["open_microphone_settings"]]);
	});

	it.each(["linux", "windows"] as const)(
		"offers no settings on %s",
		(platform) => {
			runningOn(platform);
			voiceMessageToasts.showProblem("permissionBlocked");
			expect(shownToast().action).toBeUndefined();
		},
	);
});

describe("every other problem", () => {
	it.each(problems.filter((problem) => problem !== "permissionBlocked"))(
		"drops the button of the toast it replaces: %s",
		(problem) => {
			runningOn("android");
			voiceMessageToasts.showProblem(problem);
			const [, options] = toastError.mock.lastCall ?? [];
			expect(options).toHaveProperty("action", undefined);
		},
	);
});

describe("a voice message that could not be sent", () => {
	it("is reported in the same toast with the error to copy", () => {
		voiceMessageToasts.showSendFailure(new Error("offline"));
		expect(shownToast()).toMatchObject({
			message: errors.sendFailed,
			id: VOICE_MESSAGE_TOAST_ID,
			action: { label: "Copy error details" },
		});
	});

	it.each(["SessionCleared", "NotSignedIn"] as const)(
		"is not reported after the session ended (%s)",
		(kind) => {
			voiceMessageToasts.showSendFailure(
				new ApiError({
					message: "gone",
					request: { method: "POST", path: "/" },
					kind,
				}),
			);
			expect(toastError).not.toHaveBeenCalled();
		},
	);
});

describe("while the page is hidden", () => {
	const shownMessages = () =>
		toastError.mock.calls.map(([message]) => message);

	beforeEach(() => {
		setVisibility("hidden");
	});

	it.each(problems)("the problem %s waits to be seen", (problem) => {
		voiceMessageToasts.showProblem(problem);
		expect(shownMessages()).toEqual([]);

		setVisibility("visible");
		expect(shownMessages()).toEqual([errors[problem]]);
	});

	it("a message that could not be sent waits to be seen", () => {
		voiceMessageToasts.showSendFailure(new Error("offline"));
		expect(shownMessages()).toEqual([]);

		setVisibility("visible");
		expect(shownMessages()).toEqual([errors.sendFailed]);
	});

	it("a toast waits on when the page stays hidden", () => {
		voiceMessageToasts.showProblem("hidden");
		setVisibility("hidden");
		expect(shownMessages()).toEqual([]);

		setVisibility("visible");
		expect(shownMessages()).toEqual([errors.hidden]);
	});

	it("is shown once, however often the page comes back", () => {
		voiceMessageToasts.showProblem("silenced");
		for (const state of ["visible", "hidden", "visible"] as const)
			setVisibility(state);
		expect(shownMessages()).toEqual([errors.silenced]);
	});

	it("the last of several waits, as it would replace the others", () => {
		voiceMessageToasts.showProblem("interrupted");
		voiceMessageToasts.showSendFailure(new Error("offline"));
		setVisibility("visible");
		expect(shownMessages()).toEqual([errors.sendFailed]);
	});

	it("what is shown right away leaves nothing waiting", () => {
		voiceMessageToasts.showProblem("hidden");
		Object.defineProperty(document, "visibilityState", {
			value: "visible",
			configurable: true,
		});
		voiceMessageToasts.showProblem("muted");
		setVisibility("visible");
		expect(shownMessages()).toEqual([errors.muted]);
	});
});

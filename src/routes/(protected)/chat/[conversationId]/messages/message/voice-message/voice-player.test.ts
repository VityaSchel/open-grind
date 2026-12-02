import { afterEach, describe, expect, it, vi } from "vitest";

const { toastError, showErrorToast, openExternalLink, canDecodeAac } =
	vi.hoisted(() => ({
		toastError: vi.fn(),
		showErrorToast: vi.fn(),
		openExternalLink: vi.fn(),
		canDecodeAac: vi.fn(() => true),
	}));

vi.mock("svelte-sonner", () => ({ toast: { error: toastError } }));
vi.mock("#lib/api/error-toast.ts", () => ({ showErrorToast }));
vi.mock("#lib/api/sign-out.ts", () => ({ onSignOut: vi.fn() }));
vi.mock("#lib/platform/link-opener.ts", () => ({ openExternalLink }));
vi.mock("#lib/platform/video-codecs.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/platform/video-codecs.ts")>()),
	canDecodeAac,
}));

import { CODECS_GUIDE } from "#lib/platform/codecs-guide.ts";
import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import { voicePlayback } from "./voice-player.svelte";

const PLAY_FAILED = "Couldn’t play voice message";
const DECODER_MISSING =
	"Playing voice messages needs an AAC decoder, which isn’t installed on this system";
const failure = new DOMException("No supported source", "NotSupportedError");

class SilentAudio extends EventTarget {
	src = "";
	currentTime = 0;
	error = null;
	paused = true;
	play = () => Promise.resolve();
	pause = () => {};
	load = () => {};
	removeAttribute = () => {};
}

vi.stubGlobal("Audio", SilentAudio);

function failToPlay(): Promise<void> {
	return voicePlayback.play({
		key: "900001",
		source: () => Promise.reject(failure),
	});
}

afterEach(() => {
	voicePlayback.stop();
	resetPlatform();
	vi.clearAllMocks();
});

describe("reporting a voice message that fails to play", () => {
	it("points Linux without an AAC decoder to the codecs guide", async () => {
		runningOn("linux");
		canDecodeAac.mockReturnValue(false);

		await failToPlay();

		expect(showErrorToast).not.toHaveBeenCalled();
		expect(toastError).toHaveBeenCalledExactlyOnceWith(DECODER_MISSING, {
			action: { label: "How to install", onClick: expect.any(Function) },
		});
		expect(openExternalLink).not.toHaveBeenCalled();

		const [, { action }] = toastError.mock.calls[0] as [
			string,
			{ action: { onClick: () => void } },
		];
		action.onClick();

		expect(openExternalLink).toHaveBeenCalledExactlyOnceWith(CODECS_GUIDE);
	});

	it("shows the failure on Linux that can decode AAC", async () => {
		runningOn("linux");
		canDecodeAac.mockReturnValue(true);

		await failToPlay();

		expect(toastError).not.toHaveBeenCalled();
		expect(showErrorToast).toHaveBeenCalledExactlyOnceWith({
			label: PLAY_FAILED,
			error: failure,
		});
	});

	it.each(["android", "ios", "macos", "windows"] as const)(
		"shows the failure on %s, which always has a decoder",
		async (platform) => {
			runningOn(platform);
			canDecodeAac.mockReturnValue(false);

			await failToPlay();

			expect(toastError).not.toHaveBeenCalled();
			expect(showErrorToast).toHaveBeenCalledExactlyOnceWith({
				label: PLAY_FAILED,
				error: failure,
			});
		},
	);
});

// @vitest-environment jsdom

import { describe, expect, it, vi } from "vitest";

import { audio, loadVoice } from "./voice-message-mocks-test-helpers.svelte";
import {
	at,
	BAR_COUNT,
	LOADED,
	nextFrame,
	playTo,
	pointer,
	renderVoice,
	revealVoices,
	settled,
	solidBars,
	useVoiceMessage,
} from "./voice-message-test-helpers";
import { bubbleWidthPx } from "./voice-shape";

vi.mock(
	"./voice-player.svelte",
	async () =>
		(await import("./voice-message-mocks-test-helpers.svelte")).player,
);
vi.mock("./voice-loading", async (importOriginal) => ({
	...(await importOriginal<typeof import("./voice-loading")>()),
	loadVoice: (await import("./voice-message-mocks-test-helpers.svelte"))
		.loadVoice,
}));
vi.mock(
	"../media-renewal",
	async () =>
		(await import("./voice-message-mocks-test-helpers.svelte")).renewal,
);
vi.mock(
	"../../../message-composer/voice-message/voice-recording-keeper.svelte",
	async () =>
		(await import("./voice-message-mocks-test-helpers.svelte")).keeper,
);

useVoiceMessage();

describe("scrubbing a playing voice message", () => {
	it("silences it while the mouse scrubs and plays on from where it is let go", async () => {
		const { play, waveform, state } = renderVoice();
		await playTo({ play, seconds: 2 });
		const plays = audio.play.mock.calls.length;

		pointer({ target: waveform, type: "pointerdown", x: at(0.25) });
		expect(audio.paused).toBe(true);
		pointer({ target: waveform, type: "pointermove", x: at(0.5) });
		expect(state()).toBe("playing");
		expect(audio.play).toHaveBeenCalledTimes(plays);

		pointer({ target: waveform, type: "pointerup", x: at(0.5) });
		await settled();

		expect(audio.play).toHaveBeenCalledTimes(plays + 1);
		expect(audio.currentTime).toBeCloseTo(10.5);
		expect(state()).toBe("playing");
	});

	it("silences it once a finger starts scrubbing and plays on once it lifts", async () => {
		const { play, waveform, state } = renderVoice();
		await playTo({ play, seconds: 2 });
		const plays = audio.play.mock.calls.length;

		pointer({
			target: waveform,
			type: "pointerdown",
			pointerType: "touch",
			x: at(0.2),
		});
		expect(audio.paused).toBe(false);
		pointer({
			target: waveform,
			type: "pointermove",
			pointerType: "touch",
			x: at(0.6),
		});
		expect(audio.paused).toBe(true);
		pointer({
			target: waveform,
			type: "pointerup",
			pointerType: "touch",
			x: at(0.6),
		});
		await settled();

		expect(audio.play).toHaveBeenCalledTimes(plays + 1);
		expect(audio.currentTime).toBeCloseTo(12.6);
		expect(state()).toBe("playing");
	});

	it("plays on from the spot a cancelled scrub reached", async () => {
		const { play, waveform } = renderVoice();
		await playTo({ play, seconds: 2 });
		const plays = audio.play.mock.calls.length;

		pointer({ target: waveform, type: "pointerdown", x: at(0.75) });
		pointer({ target: waveform, type: "pointercancel", x: at(0.75) });
		await settled();

		expect(audio.play).toHaveBeenCalledTimes(plays + 1);
		expect(audio.currentTime).toBeCloseTo(15.75);
	});

	it("jumps once without silencing it for a tap", async () => {
		const { play, waveform, state } = renderVoice();
		await playTo({ play, seconds: 2 });
		const pauses = audio.pause.mock.calls.length;

		pointer({
			target: waveform,
			type: "pointerdown",
			pointerType: "touch",
			x: at(0.5),
		});
		pointer({
			target: waveform,
			type: "pointerup",
			pointerType: "touch",
			x: at(0.5),
		});

		expect(audio.pause).toHaveBeenCalledTimes(pauses);
		expect(audio.currentTime).toBeCloseTo(10.5);
		expect(state()).toBe("playing");
	});
});

describe("timing a voice message by its audio", () => {
	it("fills every bar as audio shorter than the message says ends", async () => {
		loadVoice.mockResolvedValue({ ...LOADED, durationMs: 4000 });
		const { play, bars, time } = renderVoice({ body: { length: 4600 } });

		await playTo({ play, seconds: 4 });

		expect(solidBars(bars())).toEqual(
			Array.from({ length: BAR_COUNT }, () => true),
		);
		expect(time()).toBe("0:04");
	});

	it("keeps bars to fill while audio longer than the message says still plays", async () => {
		loadVoice.mockResolvedValue({ ...LOADED, durationMs: 1500 });
		const { play, bars } = renderVoice({ body: { length: 1300 } });

		await playTo({ play, seconds: 1.3 });
		expect(solidBars(bars()).filter(Boolean).length).toBeLessThan(
			BAR_COUNT,
		);

		audio.currentTime = 1.5;
		nextFrame();
		expect(solidBars(bars()).every(Boolean)).toBe(true);
	});

	it("shows the audio's own length once measured and keeps the width the message declares", async () => {
		loadVoice.mockResolvedValue({ ...LOADED, durationMs: 3400 });
		const { time, bubble } = renderVoice({ body: { length: 4600 } });

		expect(time()).toBe("0:05");
		revealVoices();
		await settled();

		expect(time()).toBe("0:03");
		expect(bubble.style.width).toBe(`${bubbleWidthPx(4600)}px`);
	});
});

import { describe, expect, it } from "vitest";

import {
	barCountFor,
	barHeights,
	bubbleWidthPx,
	formatVoiceLength,
	formatVoicePosition,
	LOUDEST_BAR_PX,
	playedBars,
	QUIETEST_BAR_PX,
	waveformLevels,
} from "./voice-shape";

describe("bubbleWidthPx", () => {
	it.each([
		[0, 160],
		[2000, 194],
		[7500, 225],
		[30_000, 290],
		[65_000, 290],
		[-5, 160],
	])("is %i px wide for %i ms", (lengthMs, widthPx) => {
		expect(bubbleWidthPx(lengthMs)).toBe(widthPx);
	});

	it("grows with every second up to half a minute", () => {
		const widths = [1, 2, 5, 10, 20, 30].map((seconds) =>
			bubbleWidthPx(seconds * 1000),
		);
		expect(widths).toEqual([...widths].sort((a, b) => a - b));
		expect(new Set(widths).size).toBe(widths.length);
	});
});

describe("barCountFor", () => {
	it.each([
		[0, 1],
		[3, 1],
		[8, 2],
		[13, 3],
		[226, 45],
	])("fits bars of 3 px, 2 px apart, into %i px: %i", (widthPx, count) => {
		expect(barCountFor(widthPx)).toBe(count);
	});
});

describe("formatting", () => {
	it.each([
		[0, "0:00"],
		[499, "0:00"],
		[500, "0:01"],
		[7400, "0:07"],
		[59_600, "1:00"],
		[65_000, "1:05"],
		[-1, "0:00"],
	])("rounds a length of %i ms to %s", (ms, text) => {
		expect(formatVoiceLength(ms)).toBe(text);
	});

	it.each([
		[0, "0:00"],
		[999, "0:00"],
		[1000, "0:01"],
		[7999, "0:07"],
		[61_000, "1:01"],
		[-1, "0:00"],
	])("counts a position of %i ms as %s", (ms, text) => {
		expect(formatVoicePosition(ms)).toBe(text);
	});
});

describe("waveformLevels", () => {
	it("measures each stretch's loudness against the loudest", () => {
		const samples = new Float32Array([0.5, -0.5, 0.25, -0.25, 0, 0, 1, -1]);
		expect(waveformLevels(samples, 4)).toEqual([0.5, 0.25, 0, 1]);
	});

	it("is silent for silence", () => {
		expect(waveformLevels(new Float32Array(10), 5)).toEqual([
			0, 0, 0, 0, 0,
		]);
	});

	it("leaves no stretch out when the samples do not divide evenly", () => {
		const samples = new Float32Array(10).fill(0.1);
		samples[9] = 1;
		const levels = waveformLevels(samples, 3);
		expect(levels).toHaveLength(3);
		expect(levels.at(-1)).toBeGreaterThan(levels[0]!);
	});

	it("gives empty stretches nothing when there are fewer samples than levels", () => {
		const levels = waveformLevels(new Float32Array([1]), 3);
		expect(levels).toHaveLength(3);
		expect(Math.max(...levels)).toBe(1);
	});
});

describe("barHeights", () => {
	it("keeps the loudest of the levels each bar covers", () => {
		expect(barHeights({ levels: [0, 1, 0, 0, 0.5, 0], count: 3 })).toEqual([
			LOUDEST_BAR_PX,
			QUIETEST_BAR_PX,
			12,
		]);
	});

	it("never draws a bar lower than the quietest height", () => {
		expect(barHeights({ levels: [0, 0], count: 2 })).toEqual([
			QUIETEST_BAR_PX,
			QUIETEST_BAR_PX,
		]);
	});

	it("spreads few levels over more bars", () => {
		expect(barHeights({ levels: [1, 0], count: 4 })).toEqual([
			LOUDEST_BAR_PX,
			LOUDEST_BAR_PX,
			QUIETEST_BAR_PX,
			QUIETEST_BAR_PX,
		]);
	});
});

describe("playedBars", () => {
	it.each([
		[0, 0],
		[2500, 5],
		[9999, 19],
		[10_000, 20],
		[12_000, 20],
	])("has played %i ms of 10 s over 20 bars: %i", (positionMs, bars) => {
		expect(playedBars({ count: 20, positionMs, lengthMs: 10_000 })).toBe(
			bars,
		);
	});

	it("plays nothing of a message without a length", () => {
		expect(playedBars({ count: 20, positionMs: 500, lengthMs: 0 })).toBe(0);
	});
});

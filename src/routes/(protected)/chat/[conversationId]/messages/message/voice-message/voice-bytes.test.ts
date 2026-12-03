import { describe, expect, it } from "vitest";

import { adtsPrefix, LONGEST_VOICE_MS } from "./voice-bytes";
import {
	adtsBytes,
	adtsFrame,
	FRAME_MS,
	repeated,
} from "./voice-bytes-test-helpers";

function framesIn(
	bytes: Uint8Array<ArrayBuffer>,
	longestMs = LONGEST_VOICE_MS,
): number[] | null {
	const kept = adtsPrefix({ bytes, longestMs });
	return kept === null ? null : [...kept.bytes];
}

const ascii = (text: string) =>
	Array.from(text, (character) => character.charCodeAt(0));

describe("finding the ADTS frames of a voice message", () => {
	it.each([
		["nothing", []],
		["less than a header", adtsFrame().slice(0, 6)],
		["a WAV file", ascii("RIFF$\0\0\0WAVEfmt ")],
		["an MP4 file", [0, 0, 0, 0x20, ...ascii("ftypM4A ")]],
		["an MP3 frame", [0xff, 0xfb, 0x90, 0x64, 0, 0, 0, 0]],
		[
			"a first frame with an unknown sample rate",
			adtsFrame({ rateIndex: 15 }),
		],
	])("finds none in %s", (_what, bytes) => {
		expect(framesIn(new Uint8Array(bytes))).toBeNull();
	});

	it("keeps every frame of a whole file", () => {
		const bytes = adtsBytes(
			adtsFrame({ payload: [1] }),
			adtsFrame({ payload: [2, 3, 4, 5, 6] }),
			adtsFrame({ payload: [7, 8] }),
		);

		expect(framesIn(bytes)).toEqual([...bytes]);
	});

	it.each([
		["its header", 5],
		["its payload", adtsFrame().length - 1],
	])("drops a last frame cut short in %s", (_where, kept) => {
		const whole = adtsBytes(...repeated(2));
		const cut = adtsFrame({ payload: [9, 9, 9] }).slice(0, kept);

		expect(framesIn(adtsBytes([...whole], cut))).toEqual([...whole]);
	});

	it.each([
		["bytes that are not a header", [0, 0, 0, 0, 0, 0, 0, 0]],
		["a header of another layer", [0xff, 0xf3, ...adtsFrame().slice(2)]],
		["a reserved sample rate", adtsFrame({ rateIndex: 13 })],
		["an explicit sample rate", adtsFrame({ rateIndex: 15 })],
		["a frame shorter than its header", adtsFrame({ frameBytes: 6 })],
		["a frame with no length", adtsFrame({ frameBytes: 0 })],
	])("stops at %s", (_what, broken) => {
		const before = adtsBytes(...repeated(2));

		expect(
			framesIn(adtsBytes([...before], broken, ...repeated(2))),
		).toEqual([...before]);
	});

	it("keeps only the frames that fit in the longest a voice message may last", () => {
		const bytes = adtsBytes(...repeated(5));
		const three = [...adtsBytes(...repeated(3))];

		expect(framesIn(bytes, 3 * FRAME_MS)).toEqual(three);
		expect(framesIn(bytes, 3 * FRAME_MS + 10)).toEqual(three);
		expect(framesIn(bytes, 5 * FRAME_MS)).toEqual([...bytes]);
	});

	it("times a frame by its raw blocks and its own sample rate", () => {
		const twoBlocks = adtsFrame({ blocks: 2 });
		const eightKhz = adtsFrame({ rateIndex: 11 });
		const bytes = adtsBytes(twoBlocks, eightKhz, adtsFrame());

		expect(framesIn(bytes, 4 * FRAME_MS)).toEqual([
			...adtsBytes(twoBlocks, eightKhz),
		]);
	});

	it("steps over frames by their length when they carry a CRC", () => {
		const bytes = adtsBytes(
			adtsFrame({ crc: true, payload: [1, 2, 3] }),
			adtsFrame({ crc: true, payload: [4] }),
			adtsFrame(),
		);

		expect(framesIn(bytes)).toEqual([...bytes]);
	});
});

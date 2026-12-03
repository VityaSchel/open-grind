import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { VoiceAudio } from "#lib/platform/voice-audio.ts";

const { readVoiceAudio } = vi.hoisted(() => ({
	readVoiceAudio:
		vi.fn<
			(request: {
				url: string;
				contentType: string | null;
			}) => Promise<VoiceAudio>
		>(),
}));

vi.mock("#lib/platform/voice-audio.ts", () => ({ readVoiceAudio }));

import type { MediaFailure } from "#lib/platform/media-failure.ts";
import {
	adtsBytes,
	adtsFrame,
	FRAME_MS,
	repeated,
} from "./voice-bytes-test-helpers";
import { forgetVoices, loadVoice, VoiceLoadError } from "./voice-loading";
import { WAVEFORM_LEVELS, waveformLevels } from "./voice-shape";

const URL_OF = (key: string) => `https://cdns.grindr.com/audio/${key}.aac`;
const KEPT = 24;
const FRAMES_IN_TWO_MINUTES = 1875;
const WAVE = Array.from("RIFF$\0\0\0WAVEfmt ", (character) =>
	character.charCodeAt(0),
);

type Context = { channels: number; length: number; sampleRate: number };

let made: { url: string; blob: Blob }[];
let revoked: string[];
let contexts: Context[];
let decodeAudio: (bytes: ArrayBuffer) => Promise<AudioBuffer>;

const samples = Float32Array.from({ length: 1600 }, (_, index) =>
	index < 800 ? 0.5 : 0.1,
);

class FakeOfflineAudioContext {
	constructor(channels: number, length: number, sampleRate: number) {
		contexts.push({ channels, length, sampleRate });
	}

	decodeAudioData(bytes: ArrayBuffer): Promise<AudioBuffer> {
		return decodeAudio(bytes);
	}
}

function decoded({ seconds }: { seconds: number }): AudioBuffer {
	return {
		duration: seconds,
		getChannelData: () => samples,
	} as unknown as AudioBuffer;
}

function aac(): Uint8Array<ArrayBuffer> {
	return adtsBytes(...repeated(4));
}

function audioOf(type = "audio/aac", bytes = aac()): VoiceAudio {
	return { bytes, type };
}

function decodedBytes(): number[][] {
	const given: number[][] = [];
	decodeAudio = (bytes) => {
		given.push([...new Uint8Array(bytes)]);
		return Promise.resolve(decoded({ seconds: 1 }));
	};
	return given;
}

function bytesOf(blob: Blob | undefined): Promise<number[]> {
	if (blob === undefined) throw new Error("No blob was made");
	const reader = new FileReader();
	const read = new Promise<number[]>((resolve, reject) => {
		reader.addEventListener("load", () =>
			resolve([...new Uint8Array(reader.result as ArrayBuffer)]),
		);
		reader.addEventListener("error", () =>
			reject(reader.error ?? new Error("Could not read the blob")),
		);
	});
	reader.readAsArrayBuffer(blob);
	return read;
}

function load(key: string) {
	return loadVoice({ key, url: URL_OF(key), contentType: "audio/aac" });
}

async function loadAll(keys: string[]): Promise<void> {
	for (const key of keys) await load(key);
}

function srcOf(key: string): string | undefined {
	const index = readVoiceAudio.mock.calls.findIndex(
		([request]) => request.url === URL_OF(key),
	);
	return made[index]?.url;
}

const keys = (from: number, to: number) =>
	Array.from({ length: to - from + 1 }, (_, index) => `${from + index}`);

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

const urlProperties = ["createObjectURL", "revokeObjectURL"] as const;
const originals = urlProperties.map((name) =>
	Object.getOwnPropertyDescriptor(URL, name),
);

beforeEach(() => {
	made = [];
	revoked = [];
	contexts = [];
	decodeAudio = () => Promise.resolve(decoded({ seconds: 2.5 }));
	readVoiceAudio.mockReset();
	readVoiceAudio.mockImplementation(() => Promise.resolve(audioOf()));
	Object.defineProperty(URL, "createObjectURL", {
		configurable: true,
		value: (blob: Blob) => {
			const url = `blob:voice-${made.length + 1}`;
			made.push({ url, blob });
			return url;
		},
	});
	Object.defineProperty(URL, "revokeObjectURL", {
		configurable: true,
		value: (url: string) => revoked.push(url),
	});
	vi.stubGlobal("OfflineAudioContext", FakeOfflineAudioContext);
});

afterEach(() => {
	forgetVoices();
	urlProperties.forEach((name, index) => {
		const original = originals[index];
		if (original === undefined) Reflect.deleteProperty(URL, name);
		else Object.defineProperty(URL, name, original);
	});
	vi.unstubAllGlobals();
	vi.restoreAllMocks();
});

describe("loading a voice message", () => {
	it("reads the audio at the message's url with its type", async () => {
		await loadVoice({
			key: "1",
			url: URL_OF("1"),
			contentType: "audio/mp4",
		});
		expect(readVoiceAudio.mock.calls).toEqual([
			[{ url: URL_OF("1"), contentType: "audio/mp4" }],
		]);
	});

	it("plays the audio it read from a blob URL of its type", async () => {
		readVoiceAudio.mockResolvedValue(audioOf("audio/aacp"));
		const voice = await load("1");

		expect(made).toHaveLength(1);
		expect(voice.src).toBe(made[0]?.url);
		expect(made[0]?.blob.type).toBe("audio/aacp");
		expect(await bytesOf(made[0]?.blob)).toEqual([...aac()]);
	});

	it("decodes one channel at 16 kHz", async () => {
		await load("1");
		expect(contexts).toEqual([
			{ channels: 1, length: 1, sampleRate: 16_000 },
		]);
	});

	it("draws the waveform from the decoded audio and measures the length from its frames", async () => {
		const voice = await load("1");

		expect(voice.levels).toEqual(waveformLevels(samples));
		expect(voice.levels).toHaveLength(WAVEFORM_LEVELS);
		expect(Math.max(...(voice.levels ?? []))).toBe(1);
		expect(voice.durationMs).toBe(4 * FRAME_MS);
	});

	it("decodes the same bytes it read", async () => {
		const bytes = adtsBytes(
			adtsFrame({ payload: [9, 8, 7] }),
			adtsFrame({ payload: [6] }),
		);
		readVoiceAudio.mockResolvedValue(audioOf("audio/aac", bytes));
		const given = decodedBytes();
		await load("1");

		expect(given).toEqual([[...bytes]]);
	});

	it("plays audio that is not ADTS without drawing its waveform", async () => {
		readVoiceAudio.mockResolvedValue(
			audioOf("audio/wav", new Uint8Array(WAVE)),
		);
		const voice = await load("1");

		expect(voice).toEqual({
			src: made[0]?.url,
			levels: null,
			durationMs: null,
		});
		expect(contexts).toEqual([]);
		expect(await bytesOf(made[0]?.blob)).toEqual(WAVE);
	});

	it("draws the waveform of the demo's audio, which is not ADTS", async () => {
		vi.stubGlobal("__DEMO__", true);
		readVoiceAudio.mockResolvedValue(
			audioOf("audio/wav", new Uint8Array(WAVE)),
		);
		const given = decodedBytes();
		const voice = await load("1");

		expect(given).toEqual([WAVE]);
		expect(voice.levels).toEqual(waveformLevels(samples));
		expect(voice.durationMs).toBe(1000);
	});

	it("plays and draws only the first two minutes of a longer voice message", async () => {
		const twoMinutes = repeated(FRAMES_IN_TWO_MINUTES);
		const longer = adtsBytes(
			...twoMinutes,
			adtsFrame({ payload: [0xee, 0xee] }),
		);
		readVoiceAudio.mockResolvedValue(audioOf("audio/aac", longer));
		const given = decodedBytes();
		await load("1");
		const kept = [...adtsBytes(...twoMinutes)];

		expect(given).toEqual([kept]);
		expect(await bytesOf(made[0]?.blob)).toEqual(kept);
	});

	it("reads each voice message once", async () => {
		const first = await load("1");
		const second = await load("1");

		expect(second).toBe(first);
		expect(readVoiceAudio).toHaveBeenCalledOnce();
		expect(made).toHaveLength(1);
	});

	it("shares one read between loads that overlap", async () => {
		const read = Promise.withResolvers<VoiceAudio>();
		readVoiceAudio.mockReturnValueOnce(read.promise);
		const first = load("1");
		const second = load("1");
		read.resolve(audioOf());

		expect(await second).toBe(await first);
		expect(readVoiceAudio).toHaveBeenCalledOnce();
	});

	it.each([
		[
			"rejects its audio",
			() => {
				decodeAudio = () =>
					Promise.reject(
						new DOMException("Unable to decode", "EncodingError"),
					);
			},
		],
		[
			"throws on its audio",
			() => {
				decodeAudio = () => {
					throw new DOMException("Unable to decode", "EncodingError");
				};
			},
		],
		[
			"cannot be made",
			() => {
				vi.stubGlobal(
					"OfflineAudioContext",
					class {
						constructor() {
							throw new DOMException(
								"No audio",
								"NotSupportedError",
							);
						}
					},
				);
			},
		],
		["is missing", () => vi.stubGlobal("OfflineAudioContext", undefined)],
	])(
		"still plays a voice message when the decoder %s",
		async (_how, breakDecoder) => {
			const logged = vi
				.spyOn(console, "error")
				.mockImplementation(() => {});
			breakDecoder();
			const voice = await load("1");

			expect(voice).toEqual({
				src: made[0]?.url,
				levels: null,
				durationMs: 4 * FRAME_MS,
			});
			expect(logged).toHaveBeenCalledOnce();
			expect(await bytesOf(made[0]?.blob)).toEqual([...aac()]);
		},
	);
});

describe("failing to load a voice message", () => {
	const failure = (overrides: Partial<MediaFailure>): MediaFailure => ({
		kind: "status",
		status: null,
		phase: null,
		host: "cdns.grindr.com",
		signatureExpired: false,
		...overrides,
	});

	it.each([
		["renews a refused signature", failure({ status: 403 }), "renew"],
		[
			"retries a dropped connection",
			failure({ kind: "transport" }),
			"retry",
		],
		["gives up on a missing file", failure({ status: 404 }), "none"],
		["gives up on an error it cannot read", new Error("ipc"), "none"],
		["gives up on a bare message", "offline", "none"],
	])("%s", async (_what, error, remedy) => {
		readVoiceAudio.mockRejectedValue(error);
		const loading = load("1");

		await expect(loading).rejects.toBeInstanceOf(VoiceLoadError);
		await expect(loading).rejects.toMatchObject({ remedy, cause: error });
	});

	it("makes no blob URL for audio it could not read", async () => {
		readVoiceAudio.mockRejectedValue(new Error("ipc"));
		await expect(load("1")).rejects.toThrow();
		expect(made).toEqual([]);
	});

	it("reads again after a failure", async () => {
		readVoiceAudio.mockRejectedValueOnce(failure({ kind: "transport" }));
		await expect(load("1")).rejects.toThrow();
		const voice = await load("1");

		expect(readVoiceAudio).toHaveBeenCalledTimes(2);
		expect(voice.src).toBe(made[0]?.url);
	});
});

describe("keeping loaded voice messages", () => {
	it(`keeps the ${KEPT} voice messages used last`, async () => {
		await loadAll(keys(1, KEPT + 1));

		expect(revoked).toEqual([srcOf("1")]);
		await load("2");
		expect(readVoiceAudio).toHaveBeenCalledTimes(KEPT + 1);
		await load("1");
		expect(readVoiceAudio).toHaveBeenCalledTimes(KEPT + 2);
	});

	it("counts a voice message used again as used last", async () => {
		await loadAll(keys(1, KEPT));
		await load("1");
		await load(`${KEPT + 1}`);

		expect(revoked).toEqual([srcOf("2")]);
		await load("1");
		expect(readVoiceAudio).toHaveBeenCalledTimes(KEPT + 1);
	});

	it("keeps a voice message the player still needs", async () => {
		await loadAll(keys(1, KEPT));
		await loadVoice({
			key: `${KEPT + 1}`,
			url: URL_OF(`${KEPT + 1}`),
			contentType: "audio/aac",
			keep: (key) => key === "1",
		});

		expect(revoked).toEqual([srcOf("2")]);
		await load("1");
		expect(readVoiceAudio).toHaveBeenCalledTimes(KEPT + 1);
	});

	it("never lets go of a voice message that is still loading", async () => {
		const loadingKeys = keys(1, KEPT + 6);
		const reads = loadingKeys.map(() => {
			const read = Promise.withResolvers<VoiceAudio>();
			readVoiceAudio.mockReturnValueOnce(read.promise);
			return read;
		});
		const loading = loadingKeys.map((key) => load(key));
		for (const read of reads) read.resolve(audioOf());
		const loaded = (await Promise.all(loading)).map(({ src }) => src);

		expect(revoked).toEqual([]);
		expect(loaded).toEqual(made.map(({ url }) => url));

		await load(`${KEPT + 7}`);
		const evicted = loaded.slice(0, 7);
		const kept: string[] = [];
		for (const key of keys(8, KEPT + 7)) kept.push((await load(key)).src);

		expect(revoked).toEqual(evicted);
		expect(readVoiceAudio).toHaveBeenCalledTimes(KEPT + 7);
		expect([...revoked, ...kept].toSorted()).toEqual(
			made.map(({ url }) => url).toSorted(),
		);
	});

	it("forgets every voice message", async () => {
		await loadAll(["1", "2"]);
		forgetVoices();

		expect(revoked).toEqual([srcOf("1"), srcOf("2")]);
		await load("1");
		expect(readVoiceAudio).toHaveBeenCalledTimes(3);
	});

	it.each([
		[
			"read",
			() => {
				const read = Promise.withResolvers<VoiceAudio>();
				readVoiceAudio.mockReturnValueOnce(read.promise);
				return () => read.resolve(audioOf());
			},
		],
		[
			"decoded",
			() => {
				const decoding = Promise.withResolvers<AudioBuffer>();
				decodeAudio = () => decoding.promise;
				return () => decoding.resolve(decoded({ seconds: 1 }));
			},
		],
	])(
		"refuses a voice message %s after everything was forgotten",
		async (_stage, hold) => {
			const finish = hold();
			const loading = load("1");
			await settle();
			forgetVoices();
			finish();

			await expect(loading).rejects.toBeInstanceOf(VoiceLoadError);
			await expect(loading).rejects.toMatchObject({ remedy: "none" });
			expect(made).toEqual([]);

			decodeAudio = () => Promise.resolve(decoded({ seconds: 1 }));
			const again = await load("1");

			expect(readVoiceAudio).toHaveBeenCalledTimes(2);
			expect(again.src).toBe(made[0]?.url);
		},
	);
});

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { mediaUploadResponseSchema } from "#lib/api/messaging/chat-media.ts";
import {
	demoAnswerVoicePing,
	demoBeginVoice,
	demoCancelVoice,
	demoFinishVoice,
	demoRoute,
	demoStartVoice,
	demoUploadVoice,
	demoVoiceAudio,
} from "#lib/demo/index.ts";
import { apiResponseMessageSchema } from "#lib/model/messaging/messages.ts";
import type { VoiceEvent } from "#lib/platform/voice-recorder.ts";
import { demoVoiceUrl } from "./mock/voice";
import { screenshotScene } from "./screenshot-scene";

let events: VoiceEvent[];
let levels: number[];

const onEvent = (event: VoiceEvent) => {
	if (event.type === "level") levels.push(event.rms);
	else events.push(event);
};

async function settled<T>(answer: Promise<T>): Promise<T> {
	await vi.advanceTimersByTimeAsync(1000);
	return answer;
}

const start = (attempt: string) =>
	settled(demoStartVoice({ attempt, onEvent }));

async function recordFor({ attempt, ms }: { attempt: string; ms: number }) {
	await start(attempt);
	await demoBeginVoice(attempt);
	await vi.advanceTimersByTimeAsync(ms);
}

function send(message: { type: string; body: unknown }) {
	return apiResponseMessageSchema.parse(
		demoRoute({
			path: "/v4/chat/message/send",
			method: "POST",
			body: { ...message, target: { type: "Direct", targetId: 100001 } },
		}).body,
	);
}

beforeEach(() => {
	vi.useFakeTimers();
	events = [];
	levels = [];
});

afterEach(async () => {
	await demoCancelVoice(null);
	vi.useRealTimers();
	vi.unstubAllGlobals();
	screenshotScene.methodAnswers = {};
	screenshotScene.methodFaults = [];
});

describe("the demo voice recorder", () => {
	it("gets ready a moment later", async () => {
		let ready = false;
		const answer = demoStartVoice({ attempt: "a", onEvent }).finally(() => {
			ready = true;
		});
		await vi.advanceTimersByTimeAsync(0);
		expect(ready).toBe(false);
		expect(await settled(answer)).toEqual({ kind: "ready" });
	});

	it("refuses an attempt that was canceled while it got ready", async () => {
		const answer = demoStartVoice({ attempt: "a", onEvent });
		await demoCancelVoice("a");
		expect(await settled(answer)).toEqual({
			kind: "refused",
			reason: "canceled",
		});
	});

	it("ends the earlier attempt when another one starts", async () => {
		await recordFor({ attempt: "a", ms: 2000 });
		await start("b");
		expect(events).toEqual([{ type: "ended", reason: "closed" }]);
		expect(await demoFinishVoice("a")).toBeNull();
	});

	it("measures from the beginning to the finish", async () => {
		await recordFor({ attempt: "a", ms: 2500 });
		expect(await demoFinishVoice("a")).toEqual({ durationMs: 2500 });
	});

	it("has nothing to send before it began", async () => {
		await start("a");
		expect(await demoFinishVoice("a")).toBeNull();
	});

	it("has nothing to send after it was canceled", async () => {
		await recordFor({ attempt: "a", ms: 2500 });
		await demoCancelVoice("a");
		expect(await demoFinishVoice("a")).toBeNull();
	});

	it("stops by itself at 65 seconds", async () => {
		await recordFor({ attempt: "a", ms: 65_500 });
		expect(events).toEqual([{ type: "limit" }]);
		expect(await demoFinishVoice("a")).toEqual({ durationMs: 65_000 });
	});

	it("reports no limit after it was canceled", async () => {
		await recordFor({ attempt: "a", ms: 2500 });
		await demoCancelVoice(null);
		await vi.advanceTimersByTimeAsync(65_000);
		expect(events).toEqual([]);
	});

	it("speaks up and falls silent, twenty times a second", async () => {
		await recordFor({ attempt: "a", ms: 5000 });

		expect(levels).toHaveLength(100);
		expect(Math.max(...levels)).toBeGreaterThan(2500);
		expect(Math.max(...levels)).toBeLessThanOrEqual(32_767);
		expect(Math.min(...levels)).toBe(0);
		expect(levels.every(Number.isInteger)).toBe(true);
	});

	it.each([
		["finished", () => demoFinishVoice("a")],
		["canceled", () => demoCancelVoice("a")],
		["stopped by the limit", () => vi.advanceTimersByTimeAsync(65_000)],
	])("says nothing more once it is %s", async (_how, end) => {
		await recordFor({ attempt: "a", ms: 1000 });
		await end();
		const said = levels.length;

		await vi.advanceTimersByTimeAsync(5000);

		expect(levels).toHaveLength(said);
	});

	it("begins only the attempt that is ready", async () => {
		await start("a");
		expect(await demoBeginVoice("b")).toBe(false);
		expect(await demoBeginVoice("a")).toBe(true);
	});

	it("is alive as long as the page shows it", async () => {
		await recordFor({ attempt: "a", ms: 2500 });
		const ping = (showing: boolean) =>
			demoAnswerVoicePing({ attempt: "a", showing });
		expect(await ping(true)).toBe("recording");
		expect(await ping(false)).toBe("over");
		expect(await ping(true)).toBe("over");
	});

	it("waits at 65 seconds until it is finished or canceled", async () => {
		await recordFor({ attempt: "a", ms: 65_000 });
		const ping = (showing: boolean) =>
			demoAnswerVoicePing({ attempt: "a", showing });
		expect(await ping(true)).toBe("full");
		await vi.advanceTimersByTimeAsync(3_600_000);
		expect(await ping(true)).toBe("full");
		await demoCancelVoice("a");
		expect(await ping(true)).toBe("over");
	});

	it("uploads what it recorded once", async () => {
		await recordFor({ attempt: "a", ms: 2500 });
		await demoFinishVoice("a");
		const uploaded = await settled(demoUploadVoice("a"));
		expect(mediaUploadResponseSchema.parse(uploaded)).toEqual(uploaded);
		await expect(demoUploadVoice("a")).rejects.toThrow();
	});

	it("uploads nothing that was discarded after it finished", async () => {
		await recordFor({ attempt: "a", ms: 2500 });
		await demoFinishVoice("a");
		await demoCancelVoice("a");
		await expect(demoUploadVoice("a")).rejects.toThrow();
	});

	it("sends a voice message of the recorded length", async () => {
		await recordFor({ attempt: "a", ms: 2500 });
		await demoFinishVoice("a");
		const { mediaId, url } = await settled(demoUploadVoice("a"));
		expect(send({ type: "Audio", body: { mediaId } })).toMatchObject({
			type: "Audio",
			body: { mediaId, url, contentType: "audio/aac", length: 2500 },
		});
	});

	it("sends a voice message it did not record without a length", () => {
		expect(send({ type: "Audio", body: { mediaId: 5 } })).toMatchObject({
			type: "Audio",
			body: { mediaId: 5, length: null },
		});
	});
});

describe("the demo voice recorder in a screenshot scene", () => {
	beforeEach(() => {
		vi.stubGlobal("__SCREENSHOTS__", true);
	});

	it("gives the refusal of the scene", async () => {
		const refused = { kind: "refused", reason: "muted" };
		screenshotScene.methodAnswers = { voice_start: refused };
		expect(await start("a")).toEqual(refused);
	});

	it("ends the way the scene wants right after it began", async () => {
		const ended = { type: "ended", reason: "silenced" };
		screenshotScene.methodAnswers = { voice_event: ended };
		await recordFor({ attempt: "a", ms: 100 });
		expect(events).toEqual([ended]);
	});

	it("fails the upload the way the scene wants", async () => {
		const error = { kind: "Http", message: "offline" };
		screenshotScene.methodFaults = [{ command: "voice_upload", error }];
		await recordFor({ attempt: "a", ms: 2500 });
		await demoFinishVoice("a");
		await expect(demoUploadVoice("a")).rejects.toMatchObject({
			cause: error,
		});
	});
});

describe("the demo voice audio", () => {
	const SAMPLE_RATE = 8000;

	function wave(bytes: Uint8Array<ArrayBuffer>) {
		const view = new DataView(bytes.buffer, bytes.byteOffset);
		const text = (at: number) =>
			String.fromCharCode(...bytes.subarray(at, at + 4));
		return {
			riff: text(0),
			riffSize: view.getUint32(4, true),
			wave: text(8),
			fmt: text(12),
			fmtSize: view.getUint32(16, true),
			format: view.getUint16(20, true),
			channels: view.getUint16(22, true),
			sampleRate: view.getUint32(24, true),
			byteRate: view.getUint32(28, true),
			blockAlign: view.getUint16(32, true),
			bitsPerSample: view.getUint16(34, true),
			data: text(36),
			dataSize: view.getUint32(40, true),
		};
	}

	function samplesOf(bytes: Uint8Array<ArrayBuffer>): Int16Array {
		return new Int16Array(bytes.slice(44).buffer);
	}

	async function lengthMsOf(url: string): Promise<number> {
		const { bytes } = await demoVoiceAudio(url);
		return (samplesOf(bytes).length / SAMPLE_RATE) * 1000;
	}

	it("is a 16-bit mono PCM WAV file at 8 kHz", async () => {
		const audio = await demoVoiceAudio(
			demoVoiceUrl({ mediaId: 900_101, lengthMs: 1000 }),
		);

		expect(audio.type).toBe("audio/wav");
		expect(wave(audio.bytes)).toEqual({
			riff: "RIFF",
			riffSize: audio.bytes.byteLength - 8,
			wave: "WAVE",
			fmt: "fmt ",
			fmtSize: 16,
			format: 1,
			channels: 1,
			sampleRate: SAMPLE_RATE,
			byteRate: SAMPLE_RATE * 2,
			blockAlign: 2,
			bitsPerSample: 16,
			data: "data",
			dataSize: audio.bytes.byteLength - 44,
		});
	});

	it("lasts as long as its url says", async () => {
		expect(
			await lengthMsOf(
				demoVoiceUrl({ mediaId: 900_101, lengthMs: 7400 }),
			),
		).toBe(7400);
		expect(
			await lengthMsOf(
				demoVoiceUrl({ mediaId: 900_102, lengthMs: 21_000 }),
			),
		).toBe(21_000);
	});

	it("lasts as long as the recording it was uploaded from", async () => {
		await recordFor({ attempt: "a", ms: 2500 });
		await demoFinishVoice("a");
		const { url } = await settled(demoUploadVoice("a"));

		expect(url).not.toContain("?");
		expect(await lengthMsOf(url)).toBe(2500);
	});

	it("lasts four seconds when nothing says how long", async () => {
		expect(
			await lengthMsOf("https://example.com/opengrind-demo-voice/77.aac"),
		).toBe(4000);
	});

	it("is not silent", async () => {
		const { bytes } = await demoVoiceAudio(
			demoVoiceUrl({ mediaId: 900_101, lengthMs: 7400 }),
		);
		const loudest = samplesOf(bytes).reduce(
			(loudest, sample) => Math.max(loudest, Math.abs(sample)),
			0,
		);

		expect(loudest).toBeGreaterThan(5000);
	});

	it("sounds the same every time for the same message", async () => {
		const url = demoVoiceUrl({ mediaId: 900_101, lengthMs: 1000 });
		const first = await demoVoiceAudio(url);
		const second = await demoVoiceAudio(url);

		expect(samplesOf(second.bytes)).toEqual(samplesOf(first.bytes));
	});

	it("refuses a url that is not a demo voice message", async () => {
		await expect(
			demoVoiceAudio("https://cdns.grindr.com/audio/chat/900101.aac"),
		).rejects.toThrow();
	});
});

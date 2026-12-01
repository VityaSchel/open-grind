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
} from "#lib/demo/index.ts";
import { apiResponseMessageSchema } from "#lib/model/messaging/messages.ts";
import type { VoiceEvent } from "#lib/platform/voice-recorder.ts";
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

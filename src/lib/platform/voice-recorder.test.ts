import { encode } from "@msgpack/msgpack";
import { beforeEach, describe, expect, it, vi } from "vitest";

const { invokeMock, FakeChannel } = vi.hoisted(() => ({
	invokeMock: vi.fn<(command: string, args?: unknown) => Promise<unknown>>(),
	FakeChannel: class {
		onmessage: (payload: unknown) => void = () => {};
	},
}));

vi.mock("@tauri-apps/api/core", async (importOriginal) => ({
	...(await importOriginal<typeof import("@tauri-apps/api/core")>()),
	invoke: invokeMock,
	Channel: FakeChannel,
}));

import { ApiError } from "#lib/api/api-error.ts";
import { toBase64 } from "#lib/util/base64.ts";
import {
	answerVoicePing,
	beginVoice,
	cancelVoice,
	finishVoice,
	startVoice,
	uploadVoice,
	type VoiceEvent,
} from "./voice-recorder";

const attempt = "6f1c2f4e-2f0e-4b39-9a51-0f4d1a3c7e10";

function answer(value: unknown): void {
	invokeMock.mockResolvedValue(value);
}

function encodedResponse({ status, body }: { status: number; body: unknown }) {
	return toBase64(
		encode({
			status,
			body: new TextEncoder().encode(JSON.stringify(body)),
		}),
	);
}

const malformedAnswers = [null, undefined, "ready", 1, {}, []];

beforeEach(() => {
	invokeMock.mockReset();
});

describe("starting", () => {
	const start = () => startVoice({ attempt, onEvent: () => {} });

	it("passes the attempt and an event channel", async () => {
		answer({ kind: "ready" });
		await start();
		expect(invokeMock.mock.calls).toEqual([
			["voice_start", { attempt, onEvent: expect.any(FakeChannel) }],
		]);
	});

	it("reports a ready microphone", async () => {
		answer({ kind: "ready" });
		expect(await start()).toEqual({ kind: "ready" });
	});

	it.each([
		"permissionGranted",
		"permissionDeclined",
		"permissionBlocked",
		"noMicrophone",
		"muted",
		"busy",
		"hidden",
		"canceled",
		"signedOut",
		"failed",
	])("reports the refusal %s", async (reason) => {
		answer({ kind: "refused", reason });
		expect(await start()).toEqual({ kind: "refused", reason });
	});

	it.each([
		...malformedAnswers,
		{ kind: "refused", reason: "somethingNew" },
		{ kind: "recording" },
	])("never reads %j as a recording", async (value) => {
		answer(value);
		expect(await start()).toEqual({ kind: "refused", reason: "failed" });
	});
});

describe("events", () => {
	async function eventsFrom(payloads: unknown[]): Promise<VoiceEvent[]> {
		const events: VoiceEvent[] = [];
		answer({ kind: "ready" });
		await startVoice({ attempt, onEvent: (event) => events.push(event) });
		const { onEvent } = invokeMock.mock.lastCall?.[1] as {
			onEvent: InstanceType<typeof FakeChannel>;
		};
		for (const payload of payloads) onEvent.onmessage(payload);
		return events;
	}

	it("arrive in order", async () => {
		const sent = [
			{ type: "ping" },
			{ type: "level", rms: 1234 },
			{ type: "limit" },
			{ type: "ended", reason: "deviceLost" },
		];
		expect(await eventsFrom(sent)).toEqual(sent);
	});

	it.each([
		"deviceLost",
		"interrupted",
		"silenced",
		"hidden",
		"signedOut",
		"unresponsive",
		"closed",
		"failed",
	])("tell that the recording ended with %s", async (reason) => {
		const ended = { type: "ended", reason };
		expect(await eventsFrom([ended])).toEqual([ended]);
	});

	it("that make no sense are ignored", async () => {
		expect(
			await eventsFrom([
				null,
				"ping",
				{ type: "level", value: 1 },
				{ type: "ping" },
			]),
		).toEqual([{ type: "ping" }]);
	});

	it.each([
		{ type: "ended" },
		{ type: "ended", reason: "bored" },
		{ type: "ended", reason: null },
	])("read %j as a recording that failed", async (ended) => {
		expect(await eventsFrom([ended])).toEqual([
			{ type: "ended", reason: "failed" },
		]);
	});
});

describe("beginning", () => {
	it("is acknowledged only by true", async () => {
		answer(true);
		expect(await beginVoice(attempt)).toBe(true);
		expect(invokeMock.mock.calls).toEqual([["voice_begin", { attempt }]]);
	});

	it.each([false, ...malformedAnswers])(
		"is not acknowledged by %j",
		async (value) => {
			answer(value);
			expect(await beginVoice(attempt)).toBe(false);
		},
	);
});

describe("finishing", () => {
	it("reports how long the recording is", async () => {
		answer({ durationMs: 4200 });
		expect(await finishVoice(attempt)).toEqual({ durationMs: 4200 });
		expect(invokeMock.mock.calls).toEqual([["voice_finish", { attempt }]]);
	});

	it.each([...malformedAnswers, { durationMs: -1 }, { durationMs: "1" }])(
		"has nothing to send after %j",
		async (value) => {
			answer(value);
			expect(await finishVoice(attempt)).toBeNull();
		},
	);
});

describe("uploading", () => {
	const uploaded = {
		mediaId: 910_001,
		url: "https://cdns.grindr.com/grindr/chat/voice.aac",
		mediaHash: "hash-1",
	};

	it("returns the uploaded media", async () => {
		answer(encodedResponse({ status: 200, body: uploaded }));
		expect(await uploadVoice(attempt)).toEqual(uploaded);
		expect(invokeMock.mock.calls).toEqual([["voice_upload", { attempt }]]);
	});

	it("rejects when the server refuses the upload", async () => {
		answer(encodedResponse({ status: 400, body: { code: 1 } }));
		await expect(uploadVoice(attempt)).rejects.toMatchObject({
			name: "ApiError",
			response: { status: 400 },
		});
	});

	it("rejects when the answer holds no media", async () => {
		answer(encodedResponse({ status: 200, body: { mediaId: "x" } }));
		await expect(uploadVoice(attempt)).rejects.toBeInstanceOf(ApiError);
	});

	it.each(malformedAnswers)("rejects the answer %j", async (value) => {
		answer(value);
		await expect(uploadVoice(attempt)).rejects.toBeInstanceOf(ApiError);
	});

	it("keeps the kind of a backend error", async () => {
		invokeMock.mockRejectedValue({ kind: "SessionCleared" });
		await expect(uploadVoice(attempt)).rejects.toMatchObject({
			kind: "SessionCleared",
			request: { method: "POST", path: "/v5/chat/media/upload" },
		});
	});
});

describe("canceling", () => {
	it.each([attempt, null])("names the attempt %j", async (canceled) => {
		answer(null);
		await cancelVoice(canceled);
		expect(invokeMock.mock.calls).toEqual([
			["voice_cancel", { attempt: canceled }],
		]);
	});
});

describe("answering a ping", () => {
	it.each([true, false])("tells whether it shows: %j", async (showing) => {
		answer("recording");
		expect(await answerVoicePing({ attempt, showing })).toBe("recording");
		expect(invokeMock.mock.calls).toEqual([
			["voice_pong", { attempt, showing }],
		]);
	});

	it.each(["recording", "full", "over"])(
		"hears that the recording is %s",
		async (standing) => {
			answer(standing);
			expect(await answerVoicePing({ attempt, showing: true })).toBe(
				standing,
			);
		},
	);

	it.each([true, false, ...malformedAnswers])(
		"reads %j as a recording that is gone",
		async (value) => {
			answer(value);
			expect(await answerVoicePing({ attempt, showing: true })).toBe(
				"over",
			);
		},
	);
});

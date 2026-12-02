import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { invokeMock } = vi.hoisted(() => ({
	invokeMock: vi.fn<(command: string, args?: unknown) => Promise<unknown>>(),
}));

vi.mock("@tauri-apps/api/core", async (importOriginal) => ({
	...(await importOriginal<typeof import("@tauri-apps/api/core")>()),
	invoke: invokeMock,
}));

import { demoVoiceUrl } from "#lib/demo/mock/voice.ts";
import { readVoiceAudio } from "./voice-audio";

const url = "https://cdns.grindr.com/audio/chat/900001.aac?sig=abc";

beforeEach(() => {
	invokeMock.mockReset();
});

describe("reading a voice message", () => {
	it("asks the app for the audio at the url", async () => {
		invokeMock.mockResolvedValue(new ArrayBuffer(4));
		await readVoiceAudio({ url, contentType: "audio/aac" });
		expect(invokeMock.mock.calls).toEqual([
			["voice_message_audio", { url }],
		]);
	});

	it("gives the bytes it read with the type of the message", async () => {
		invokeMock.mockResolvedValue(new Uint8Array([1, 2, 3]).buffer);
		const audio = await readVoiceAudio({ url, contentType: "audio/mp4" });

		expect(audio.bytes).toBeInstanceOf(Uint8Array);
		expect([...audio.bytes]).toEqual([1, 2, 3]);
		expect(audio.type).toBe("audio/mp4");
	});

	it("gives the same bytes when the app answers with a list of numbers", async () => {
		invokeMock.mockResolvedValue([1, 2, 255]);
		const audio = await readVoiceAudio({ url, contentType: "audio/aac" });

		expect(audio.bytes).toBeInstanceOf(Uint8Array);
		expect([...audio.bytes]).toEqual([1, 2, 255]);
	});

	it("takes a message without a type for AAC", async () => {
		invokeMock.mockResolvedValue(new ArrayBuffer(4));
		const audio = await readVoiceAudio({ url, contentType: null });
		expect(audio.type).toBe("audio/aac");
	});

	it("passes a failure on as the app reported it", async () => {
		const failure = {
			kind: "status",
			status: 403,
			phase: null,
			host: "cdns.grindr.com",
			signatureExpired: true,
		};
		invokeMock.mockRejectedValue(failure);
		await expect(readVoiceAudio({ url, contentType: null })).rejects.toBe(
			failure,
		);
	});
});

describe("reading a voice message in the demo", () => {
	beforeEach(() => {
		vi.stubGlobal("__DEMO__", true);
	});

	afterEach(() => {
		vi.unstubAllGlobals();
	});

	it("makes the audio up without asking the app", async () => {
		const audio = await readVoiceAudio({
			url: demoVoiceUrl({ mediaId: 900_101, lengthMs: 1000 }),
			contentType: "audio/aac",
		});

		expect(invokeMock).not.toHaveBeenCalled();
		expect(audio.type).toBe("audio/wav");
		expect(audio.bytes.byteLength).toBe(44 + 8000 * 2);
	});

	it("refuses a url that is not a demo voice message", async () => {
		await expect(
			readVoiceAudio({ url, contentType: "audio/aac" }),
		).rejects.toThrow();
		expect(invokeMock).not.toHaveBeenCalled();
	});
});

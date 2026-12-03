import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("#lib/api/sign-out.ts", () => ({ onSignOut: vi.fn() }));
vi.mock("#lib/haptics.ts", () => ({ playHaptic: vi.fn() }));
vi.mock("#lib/platform/voice-recorder.ts", () => ({
	startVoice: vi.fn(),
	beginVoice: vi.fn(),
	finishVoice: vi.fn(),
	uploadVoice: vi.fn(),
	cancelVoice: vi.fn(() => Promise.resolve()),
	answerVoicePing: vi.fn(),
}));
vi.mock("./voice-message-toasts", () => ({ voiceMessageToasts: {} }));

import type { VoiceEnd } from "#lib/platform/voice-recorder.ts";
import {
	acknowledgeBegin,
	answerFinish,
	answerReady,
	attemptOf,
	draftOf,
	emit,
	last,
	modes,
	openRecorder,
	type Recorder,
	recordIn,
	settle,
	shownPhases,
	startIn,
	useRecorderClock,
} from "./voice-recording-test-helpers";
import { MAX_VOICE_MS, PING_PATIENCE_MS } from "./voice-recording.svelte";

let recorder: Recorder;

useRecorderClock();

beforeEach(() => {
	recorder = openRecorder();
});

const HOURS_MS = 6 * 60 * 60 * 1000;

const limit = () => emit({ recorder, event: { type: "limit" } });

async function fill({ mode }: { mode: (typeof modes)[number] }) {
	await recordIn({ recorder, mode });
	await vi.advanceTimersByTimeAsync(MAX_VOICE_MS);
	await emit({ recorder, event: { type: "level", rms: 3600 } });
	recorder.haptic.mockClear();
	await limit();
}

describe.each(modes)("a full %s recording", (mode) => {
	beforeEach(() => fill({ mode }));

	it("is locked, shown and not sent", () => {
		expect(recorder.recording.phase).toBe("locked");
		expect(recorder.recording.full).toBe(true);
		expect(recorder.recording.ending).toBeNull();
		expect(recorder.sent).not.toHaveBeenCalled();
		expect(recorder.calls.finish).toEqual([]);
		expect(recorder.bridge.cancelVoice).not.toHaveBeenCalled();
	});

	it("waits for hours with the stopwatch at the limit, asking nothing", async () => {
		recorder.calls.pong.length = 0;
		await vi.advanceTimersByTimeAsync(HOURS_MS);

		expect(recorder.recording.full).toBe(true);
		expect(recorder.recording.elapsedMs).toBe(MAX_VOICE_MS);
		expect(recorder.sent).not.toHaveBeenCalled();
		expect(recorder.calls.pong).toEqual([]);
		expect(vi.getTimerCount()).toBe(0);
	});

	it("expects no more pings, even after a late one", async () => {
		await emit({ recorder, event: { type: "ping" } });
		last(recorder.calls.pong).answer.resolve("full");
		await settle();
		expect(vi.getTimerCount()).toBe(0);
	});

	it("is silent at once", () => {
		expect(recorder.recording.loudness).toBe(0);
	});

	it("is silent whatever the recorder still says", async () => {
		await emit({ recorder, event: { type: "level", rms: 3600 } });
		expect(recorder.recording.loudness).toBe(0);
	});

	it("is not let go by lifting the finger", () => {
		recorder.recording.release();
		expect(recorder.recording.phase).toBe("locked");
		expect(recorder.sent).not.toHaveBeenCalled();
	});

	it("is sent once with the longest length there is", async () => {
		await vi.advanceTimersByTimeAsync(HOURS_MS);
		recorder.recording.send();
		recorder.recording.send();

		expect(recorder.recording.ending).toBe("sent");
		expect(recorder.recording.full).toBe(false);
		expect(recorder.sent).toHaveBeenCalledOnce();
		expect(draftOf(recorder).optimistic).toMatchObject({
			body: { length: MAX_VOICE_MS },
		});
		await answerFinish({
			recorder,
			finished: { durationMs: MAX_VOICE_MS },
		});
		expect(recorder.calls.finish.map(({ attempt }) => attempt)).toEqual([
			attemptOf(recorder),
		]);
	});

	it.each(["cancel", "dismiss", "interrupt", "destroy"] as const)(
		"is discarded by %s",
		(end) => {
			const attempt = attemptOf(recorder);
			recorder.recording[end]();
			expect(recorder.recording.phase).toBe("idle");
			expect(recorder.recording.full).toBe(false);
			expect(recorder.bridge.cancelVoice).toHaveBeenCalledWith(attempt);
			expect(recorder.sent).not.toHaveBeenCalled();
		},
	);

	it.each(["signedOut", "closed", "failed"] satisfies VoiceEnd[])(
		"goes away when the recorder ends it as %s",
		async (reason) => {
			await emit({ recorder, event: { type: "ended", reason } });
			expect(recorder.recording.phase).toBe("idle");
			expect(recorder.recording.full).toBe(false);
		},
	);

	it("hears of its limit once", async () => {
		const buzzes = recorder.haptic.mock.calls.length;
		await limit();
		expect(recorder.haptic).toHaveBeenCalledTimes(buzzes);
		expect(recorder.recording.full).toBe(true);
	});

	it("leaves the next recording its own stopwatch", async () => {
		recorder.recording.cancel();
		await vi.advanceTimersByTimeAsync(1000);
		await recordIn({ recorder, mode });
		await vi.advanceTimersByTimeAsync(1000);
		expect(recorder.recording.full).toBe(false);
		expect(recorder.recording.phase).toBe(shownPhases[mode]);
		expect(recorder.recording.elapsedMs).toBe(1000);
	});

	it("is checked when the page becomes visible again", async () => {
		recorder.calls.pong.length = 0;
		document.dispatchEvent(new Event("visibilitychange"));
		await settle();
		last(recorder.calls.pong).answer.resolve("full");
		await settle();
		expect(recorder.recording.full).toBe(true);

		document.dispatchEvent(new Event("visibilitychange"));
		await settle();
		last(recorder.calls.pong).answer.resolve("over");
		await settle();
		expect(recorder.recording.phase).toBe("idle");
	});
});

describe("the limit", () => {
	it("is felt when it locks a recording that was held", async () => {
		await fill({ mode: "hold" });
		expect(recorder.haptic).toHaveBeenCalledOnce();
	});

	it("is not felt when the recording was locked already", async () => {
		await fill({ mode: "locked" });
		expect(recorder.haptic).not.toHaveBeenCalled();
	});

	it("that the page never heard of is learned from the next answer", async () => {
		await recordIn({ recorder, mode: "hold" });
		await vi.advanceTimersByTimeAsync(PING_PATIENCE_MS);
		last(recorder.calls.pong).answer.resolve("full");
		await settle();
		expect(recorder.recording.full).toBe(true);
		expect(recorder.recording.phase).toBe("locked");
		expect(recorder.recording.elapsedMs).toBe(MAX_VOICE_MS);
	});

	it("never shows more than the longest length while the recorder goes on", async () => {
		await recordIn({ recorder, mode: "locked" });
		await vi.advanceTimersByTimeAsync(MAX_VOICE_MS + 2500);
		expect(recorder.recording.elapsedMs).toBe(MAX_VOICE_MS);
		expect(recorder.recording.full).toBe(false);
		expect(recorder.sent).not.toHaveBeenCalled();
	});

	it("that overtakes the beginning stops the stopwatch for good", async () => {
		await startIn({ recorder, mode: "locked" });
		await answerReady(recorder);
		await limit();
		await acknowledgeBegin({ recorder });
		await vi.advanceTimersByTimeAsync(1000);
		expect(recorder.recording.full).toBe(true);
		expect(recorder.recording.elapsedMs).toBe(MAX_VOICE_MS);
	});

	it("of an earlier attempt fills nothing", async () => {
		await recordIn({ recorder, mode: "locked" });
		const earlier = last(recorder.calls.start);
		recorder.recording.cancel();
		await recordIn({ recorder, mode: "hold" });
		earlier.onEvent({ type: "limit" });
		expect(recorder.recording.full).toBe(false);
		expect(recorder.recording.phase).toBe("holding");
	});

	it("after sending changes nothing", async () => {
		await recordIn({ recorder, mode: "locked" });
		await vi.advanceTimersByTimeAsync(1000);
		recorder.recording.send();
		await limit();
		expect(recorder.recording.full).toBe(false);
		expect(recorder.recording.ending).toBe("sent");
	});

	it("comes before the first moment on screen without effect", async () => {
		await startIn({ recorder, mode: "locked" });
		await limit();
		expect(recorder.recording.full).toBe(false);
		expect(recorder.recording.phase).toBe("starting");
	});
});

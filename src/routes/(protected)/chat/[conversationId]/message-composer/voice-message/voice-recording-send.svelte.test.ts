import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("#lib/api/sign-out.ts", () => ({ onSignOut: () => {} }));
vi.mock("#lib/haptics.ts", () => ({ playHaptic: vi.fn() }));
vi.mock("#lib/platform/voice-recorder.ts", () => ({
	startVoice: vi.fn(),
	beginVoice: vi.fn(),
	finishVoice: vi.fn(),
	uploadVoice: vi.fn(),
	cancelVoice: vi.fn(),
	answerVoicePing: vi.fn(),
}));
vi.mock("./voice-message-toasts", () => ({ voiceMessageToasts: {} }));

import { HANDOVER_PATIENCE_MS } from "./voice-recording-delivery";
import {
	acknowledgeBegin,
	answerFinish,
	answerReady,
	attemptOf,
	draftOf,
	last,
	LONG_ENOUGH,
	modes,
	openRecorder,
	outboundOf,
	type Recorder,
	recordIn,
	recordLongEnough,
	settle,
	shownPhases,
	startIn,
	UPLOADED,
	useRecorderClock,
	waitForTheReason,
} from "./voice-recording-test-helpers";
import { MIN_VOICE_MS, type VoiceMode } from "./voice-recording.svelte";

let recorder: Recorder;

useRecorderClock();

beforeEach(() => {
	recorder = openRecorder();
});

const waysToSend = [
	{
		way: "releasing hold-to-talk",
		mode: "hold",
		send: () => recorder.recording.release(),
	},
	{
		way: "tapping send when locked",
		mode: "locked",
		send: () => recorder.recording.send(),
	},
	{
		way: "tapping send in hold-to-talk",
		mode: "hold",
		send: () => recorder.recording.send(),
	},
] as const;

describe.each(waysToSend)("$way", ({ mode, send }) => {
	beforeEach(async () => {
		await recordIn({ recorder, mode });
		await vi.advanceTimersByTimeAsync(4321);
	});

	it("starts the exit at once", () => {
		send();
		expect(recorder.recording.phase).toBe("idle");
		expect(recorder.recording.showing).toBe(false);
		expect(recorder.recording.ending).toBe("sent");
	});

	it("stops the recorder before anything else, then sends at once", () => {
		const phases: string[] = [];
		const { finishVoice } = recorder.bridge;
		recorder.bridge.finishVoice = (attempt) => {
			phases.push(recorder.recording.phase);
			return finishVoice(attempt);
		};
		send();
		expect(phases).toEqual([shownPhases[mode]]);
		expect(recorder.order.slice(-3)).toEqual(["finish", "haptic", "send"]);
	});

	it("finishes this attempt once", async () => {
		send();
		send();
		recorder.recording.release();
		recorder.recording.send();
		await settle();
		expect(recorder.calls.finish.map(({ attempt }) => attempt)).toEqual([
			attemptOf(recorder),
		]);
		expect(recorder.sent).toHaveBeenCalledTimes(1);
	});

	it("sends one message with the length on the stopwatch", async () => {
		send();
		expect(recorder.sent.mock.calls).toEqual([
			[
				[
					{
						outbound: expect.any(Function),
						retryable: expect.any(Function),
						onDiscarded: expect.any(Function),
						optimistic: {
							type: "Audio",
							body: {
								mediaId: 0,
								mediaHash: null,
								url: "",
								contentType: "audio/aac",
								length: 4321,
								expiresAt: null,
							},
						},
					},
				],
			],
		]);
		await answerFinish({ recorder, finished: LONG_ENOUGH });
		expect(recorder.bridge.cancelVoice).not.toHaveBeenCalled();
		expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
		expect(recorder.toasts.showSendFailure).not.toHaveBeenCalled();
	});

	it("leaves nothing waiting once the conversation took the message", () => {
		send();
		expect(vi.getTimerCount()).toBe(0);
	});
});

describe("a recording", () => {
	it.each(modes)(
		"of %s mode shorter than half a second is discarded without a word",
		async (mode) => {
			await recordIn({ recorder, mode });
			await vi.advanceTimersByTimeAsync(MIN_VOICE_MS - 1);
			recorder.recording.send();
			expect(recorder.recording.phase).toBe("idle");
			expect(recorder.recording.ending).toBe("discarded");
			expect(recorder.bridge.cancelVoice.mock.calls).toEqual([
				[attemptOf(recorder)],
			]);
			await waitForTheReason();
			expect(recorder.calls.finish).toEqual([]);
			expect(recorder.sent).not.toHaveBeenCalled();
			expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
			expect(recorder.toasts.showSendFailure).not.toHaveBeenCalled();
		},
	);

	it("is stopped natively before its UI goes away", async () => {
		await recordIn({ recorder, mode: "hold" });
		const phases: string[] = [];
		recorder.bridge.cancelVoice.mockImplementation(() => {
			phases.push(recorder.recording.phase);
			return Promise.resolve();
		});
		recorder.recording.release();
		expect(phases).toEqual(["holding"]);
	});

	it("of exactly half a second is sent", async () => {
		await recordIn({ recorder, mode: "hold" });
		await vi.advanceTimersByTimeAsync(MIN_VOICE_MS);
		recorder.recording.release();
		expect(recorder.sent).toHaveBeenCalledTimes(1);
		expect(recorder.recording.ending).toBe("sent");
	});

	it.each([1, MIN_VOICE_MS - 1])(
		"long enough for the page is sent even if the recorder kept %d ms",
		async (durationMs) => {
			await recordLongEnough({ recorder, mode: "hold" });
			recorder.recording.release();
			await answerFinish({ recorder, finished: { durationMs } });
			expect(recorder.calls.upload).toHaveLength(1);
			expect(recorder.bridge.cancelVoice).not.toHaveBeenCalled();
		},
	);

	it("let go before it was rendered never begins", async () => {
		await startIn({ recorder, mode: "hold" });
		last(recorder.calls.start).answer.resolve({ kind: "ready" });
		while (recorder.recording.phase === "starting") await Promise.resolve();
		recorder.recording.release();
		await settle();
		expect(recorder.calls.begin).toEqual([]);
		expect(recorder.order).toEqual(["start", "haptic", "cancel"]);
	});

	it("of another conversation than the one on screen is interrupted", async () => {
		let conversationId = "1:2";
		const switching = openRecorder({
			conversationId: () => conversationId,
		});
		await recordLongEnough({ recorder: switching, mode: "locked" });
		conversationId = "1:3";
		switching.recording.send();
		expect(switching.sent).not.toHaveBeenCalled();
		expect(switching.calls.finish).toEqual([]);
		expect(switching.bridge.cancelVoice).toHaveBeenCalledWith(
			attemptOf(switching),
		);
		expect(switching.toasts.showProblem.mock.calls).toEqual([
			["interrupted"],
		]);
	});
});

describe("a recording whose beginning is not acknowledged yet", () => {
	async function showUnacknowledged({ mode }: { mode: VoiceMode }) {
		await startIn({ recorder, mode });
		await answerReady(recorder);
	}

	it.each(modes)(
		"is sent in %s mode after half a second on screen",
		async (mode) => {
			await showUnacknowledged({ mode });
			await vi.advanceTimersByTimeAsync(MIN_VOICE_MS);
			recorder.recording.send();
			expect(recorder.recording.ending).toBe("sent");
			await acknowledgeBegin({ recorder });
			await answerFinish({ recorder, finished: LONG_ENOUGH });
			expect(recorder.calls.upload).toHaveLength(1);
			expect(recorder.bridge.cancelVoice).not.toHaveBeenCalled();
			expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
		},
	);

	it.each(modes)(
		"is discarded quietly in %s mode after less than that",
		async (mode) => {
			await showUnacknowledged({ mode });
			await vi.advanceTimersByTimeAsync(MIN_VOICE_MS - 1);
			recorder.recording.send();
			expect(recorder.recording.ending).toBe("discarded");
			expect(recorder.bridge.cancelVoice.mock.calls).toEqual([
				[attemptOf(recorder)],
			]);
			await acknowledgeBegin({ recorder });
			await waitForTheReason();
			expect(recorder.calls.finish).toEqual([]);
			expect(recorder.sent).not.toHaveBeenCalled();
			expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
		},
	);

	it("counts its time on screen as its length", async () => {
		await showUnacknowledged({ mode: "hold" });
		await vi.advanceTimersByTimeAsync(1200);
		recorder.recording.release();
		expect(draftOf(recorder).optimistic.body).toMatchObject({
			length: 1200,
		});
	});

	it("does not count the time before the microphone was ready", async () => {
		await startIn({ recorder, mode: "hold" });
		await vi.advanceTimersByTimeAsync(2 * MIN_VOICE_MS);
		await answerReady(recorder);
		await vi.advanceTimersByTimeAsync(MIN_VOICE_MS - 1);
		recorder.recording.release();
		expect(recorder.recording.ending).toBe("discarded");
	});

	it("explains itself when nothing was kept after all", async () => {
		await showUnacknowledged({ mode: "hold" });
		await vi.advanceTimersByTimeAsync(MIN_VOICE_MS);
		recorder.recording.release();
		await acknowledgeBegin({ recorder, begun: false });
		await answerFinish({ recorder, finished: null });
		await waitForTheReason();
		expect(recorder.calls.upload).toEqual([]);
		expect(recorder.toasts.showProblem.mock.calls).toEqual([["failed"]]);
	});

	it("is sent half a second after it was shown even if it began later", async () => {
		await showUnacknowledged({ mode: "hold" });
		await vi.advanceTimersByTimeAsync(MIN_VOICE_MS - 1);
		await acknowledgeBegin({ recorder });
		await vi.advanceTimersByTimeAsync(1);
		recorder.recording.release();
		expect(recorder.recording.ending).toBe("sent");
	});
});

describe("sending", () => {
	async function sendLongEnough(target = recorder) {
		await recordLongEnough({ recorder: target, mode: "locked" });
		target.recording.send();
		await answerFinish({ recorder: target, finished: LONG_ENOUGH });
	}

	it("does nothing before the microphone is ready", async () => {
		await startIn({ recorder, mode: "locked" });
		recorder.recording.send();
		expect(recorder.recording.phase).toBe("starting");
	});

	it("does nothing without a recording", () => {
		recorder.recording.send();
		expect(recorder.recording.ending).toBeNull();
	});

	it("uploads only once the recorder has finished", async () => {
		await recordLongEnough({ recorder, mode: "locked" });
		recorder.recording.send();
		await settle();
		expect(recorder.calls.upload).toEqual([]);
		await answerFinish({ recorder, finished: LONG_ENOUGH });
		expect(last(recorder.calls.upload).attempt).toBe(attemptOf(recorder));
	});

	it("names the uploaded media in the message", async () => {
		await sendLongEnough();
		const outbound = outboundOf(recorder);
		last(recorder.calls.upload).answer.resolve(UPLOADED);
		expect(await outbound).toEqual({
			type: "Audio",
			body: { mediaId: UPLOADED.mediaId },
		});
	});

	it("finishes and uploads once however often the message is asked for", async () => {
		await sendLongEnough();
		const both = Promise.all([outboundOf(recorder), outboundOf(recorder)]);
		last(recorder.calls.upload).answer.resolve(UPLOADED);
		await both;
		expect(recorder.calls.finish).toHaveLength(1);
		expect(recorder.calls.upload).toHaveLength(1);
	});

	it("fails the message quietly and keeps the recording for another try", async () => {
		const error = new Error("offline");
		await sendLongEnough();
		const outbound = outboundOf(recorder);
		last(recorder.calls.upload).answer.reject(error);
		await expect(outbound).rejects.toBe(error);
		expect(recorder.toasts.showSendFailure).not.toHaveBeenCalled();
		expect(recorder.bridge.cancelVoice).not.toHaveBeenCalled();
		expect(draftOf(recorder).retryable?.()).toBe(true);
	});

	it("stays quiet about a failed upload after the composer is gone", async () => {
		await sendLongEnough();
		recorder.recording.destroy();
		last(recorder.calls.upload).answer.reject(new Error("offline"));
		await settle();
		expect(recorder.toasts.showSendFailure).not.toHaveBeenCalled();
	});

	it("uploads again when the failed message is tried again", async () => {
		await sendLongEnough();
		const failed = outboundOf(recorder);
		last(recorder.calls.upload).answer.reject(new Error("offline"));
		await expect(failed).rejects.toThrow();

		const retried = outboundOf(recorder);
		await settle();
		last(recorder.calls.upload).answer.resolve(UPLOADED);

		expect(await retried).toEqual({
			type: "Audio",
			body: { mediaId: UPLOADED.mediaId },
		});
		expect(recorder.calls.upload).toHaveLength(2);
		expect(recorder.calls.finish).toHaveLength(1);
	});

	it("wipes the recording once its failed message is discarded", async () => {
		await sendLongEnough();
		const failed = outboundOf(recorder);
		last(recorder.calls.upload).answer.reject(new Error("offline"));
		await expect(failed).rejects.toThrow();

		draftOf(recorder).onDiscarded?.();

		expect(recorder.bridge.cancelVoice.mock.calls).toEqual([
			[attemptOf(recorder)],
		]);
		expect(draftOf(recorder).retryable?.()).toBe(false);
	});

	it.each([
		[
			"rejects",
			(error: Error) => ({ sendMessages: () => Promise.reject(error) }),
		],
		[
			"throws",
			(error: Error) => ({
				sendMessages: () => {
					throw error;
				},
			}),
		],
	])(
		"reports once and discards when handing it over %s",
		async (_how, failWith) => {
			const error = new Error("no conversation");
			const failing = openRecorder(failWith(error));
			await recordLongEnough({ recorder: failing, mode: "locked" });
			failing.recording.send();
			await settle();
			expect(failing.toasts.showSendFailure.mock.calls).toEqual([
				[error],
			]);
			expect(failing.bridge.cancelVoice.mock.calls).toEqual([
				[attemptOf(failing)],
			]);
			expect(failing.recording.ending).toBe("sent");
			expect(vi.getTimerCount()).toBe(0);
		},
	);

	it("reports once and discards what the conversation never takes", async () => {
		const dropping = openRecorder({ sendMessages: () => {} });
		await recordLongEnough({ recorder: dropping, mode: "locked" });
		dropping.recording.send();
		await answerFinish({ recorder: dropping, finished: LONG_ENOUGH });
		await vi.advanceTimersByTimeAsync(HANDOVER_PATIENCE_MS - 1);
		expect(dropping.toasts.showSendFailure).not.toHaveBeenCalled();
		await vi.advanceTimersByTimeAsync(1);
		expect(dropping.toasts.showSendFailure).toHaveBeenCalledTimes(1);
		expect(dropping.bridge.cancelVoice.mock.calls).toEqual([
			[attemptOf(dropping)],
		]);
		expect(dropping.calls.upload).toEqual([]);
	});

	it("uploads nothing for a conversation that takes it too late", async () => {
		const dropping = openRecorder({ sendMessages: () => {} });
		await recordLongEnough({ recorder: dropping, mode: "locked" });
		dropping.recording.send();
		await answerFinish({ recorder: dropping, finished: LONG_ENOUGH });
		await vi.advanceTimersByTimeAsync(HANDOVER_PATIENCE_MS);
		await expect(outboundOf(dropping)).rejects.toThrow();
		expect(dropping.calls.upload).toEqual([]);
		expect(dropping.toasts.showSendFailure).toHaveBeenCalledTimes(1);
	});

	it("gives a slow recorder all the time it needs", async () => {
		await recordLongEnough({ recorder, mode: "locked" });
		recorder.recording.send();
		await vi.advanceTimersByTimeAsync(10 * HANDOVER_PATIENCE_MS);
		await answerFinish({ recorder, finished: LONG_ENOUGH });
		expect(recorder.calls.upload).toHaveLength(1);
		expect(recorder.toasts.showSendFailure).not.toHaveBeenCalled();
	});

	it.each([null, { durationMs: 0 }])(
		"reports that the recorder kept nothing and fails the message (%j)",
		async (finished) => {
			await recordLongEnough({ recorder, mode: "locked" });
			recorder.recording.send();
			const outbound = outboundOf(recorder);
			const failed = expect(outbound).rejects.toThrow();
			await answerFinish({ recorder, finished });
			await waitForTheReason();
			await failed;
			expect(recorder.calls.upload).toEqual([]);
			expect(recorder.toasts.showProblem.mock.calls).toEqual([
				["failed"],
			]);
			expect(recorder.toasts.showSendFailure).not.toHaveBeenCalled();
			expect(recorder.bridge.cancelVoice.mock.calls).toEqual([
				[attemptOf(recorder)],
			]);
		},
	);

	it("reports a finish that throws and discards the recording", async () => {
		await recordLongEnough({ recorder, mode: "locked" });
		recorder.recording.send();
		last(recorder.calls.finish).answer.reject(new Error("ipc"));
		await waitForTheReason();
		expect(recorder.calls.upload).toEqual([]);
		expect(recorder.bridge.cancelVoice).toHaveBeenCalledWith(
			attemptOf(recorder),
		);
		expect(recorder.toasts.showProblem.mock.calls).toEqual([["failed"]]);
	});
});

describe("while the last message is still finishing", () => {
	beforeEach(async () => {
		await recordLongEnough({ recorder, mode: "locked" });
		recorder.recording.send();
	});

	it.each(modes)("the next %s recording starts", async (mode) => {
		await recordIn({ recorder, mode });
		expect(recorder.recording.phase).toBe(shownPhases[mode]);
		expect(recorder.calls.start).toHaveLength(2);
		expect(recorder.bridge.cancelVoice).not.toHaveBeenCalled();
	});

	it("the next recording can be thrown away without losing it", async () => {
		const [finish] = recorder.calls.finish;
		await recordIn({ recorder, mode: "locked" });
		recorder.recording.cancel();
		finish?.answer.resolve(LONG_ENOUGH);
		await settle();
		expect(recorder.bridge.cancelVoice.mock.calls).toEqual([
			[attemptOf(recorder)],
		]);
		expect(recorder.calls.upload).toHaveLength(1);
	});

	it("both messages can be on their way", async () => {
		await recordLongEnough({ recorder, mode: "hold" });
		recorder.recording.release();
		for (const { answer } of recorder.calls.finish)
			answer.resolve(LONG_ENOUGH);
		await settle();
		expect(recorder.calls.upload.map(({ attempt }) => attempt)).toEqual(
			recorder.calls.start.map(({ attempt }) => attempt),
		);
	});

	it.each([
		["the composer goes away", () => recorder.recording.destroy()],
		["the user cancels", () => recorder.recording.cancel()],
		["the touch is taken away", () => recorder.recording.interrupt()],
		["the finger is lifted", () => recorder.recording.release()],
	])("it is sent all the same when %s", async (_what, happen: () => void) => {
		happen();
		expect(recorder.bridge.cancelVoice).not.toHaveBeenCalled();
		await answerFinish({ recorder, finished: LONG_ENOUGH });
		expect(recorder.calls.upload).toHaveLength(1);
		expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
	});

	it("it is sent all the same when another composer starts recording", async () => {
		const other = openRecorder();
		await recordIn({ recorder: other, mode: "locked" });
		await answerFinish({ recorder, finished: LONG_ENOUGH });
		expect(recorder.bridge.cancelVoice).not.toHaveBeenCalled();
		expect(recorder.calls.upload).toHaveLength(1);
	});

	it("it stays with its conversation when another one is opened", async () => {
		let conversationId = "1:2";
		const switching = openRecorder({
			conversationId: () => conversationId,
		});
		await recordLongEnough({ recorder: switching, mode: "locked" });
		switching.recording.send();
		conversationId = "1:3";
		await answerFinish({ recorder: switching, finished: LONG_ENOUGH });
		expect(switching.sent).toHaveBeenCalledTimes(1);
		expect(switching.calls.upload).toHaveLength(1);
		expect(switching.bridge.cancelVoice).not.toHaveBeenCalled();
	});
});

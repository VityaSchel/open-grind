import { flushSync, tick } from "svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";

const { playHaptic } = vi.hoisted(() => ({
	playHaptic: vi.fn<(kind: string) => void>(),
}));

vi.mock("#lib/api/sign-out.ts", () => ({ onSignOut: () => {} }));
vi.mock("#lib/haptics.ts", () => ({ playHaptic }));
vi.mock("#lib/platform/voice-recorder.ts", () => ({
	startVoice: vi.fn(),
	beginVoice: vi.fn(),
	finishVoice: vi.fn(),
	uploadVoice: vi.fn(),
	cancelVoice: vi.fn(),
	answerVoicePing: vi.fn(),
}));
vi.mock("./voice-message-toasts", () => ({ voiceMessageToasts: {} }));

import type { VoiceRefusal } from "#lib/platform/voice-recorder.ts";
import type { VoiceProblem } from "./voice-message-toasts";
import {
	acknowledgeBegin,
	answerReady,
	attemptOf,
	emit,
	last,
	modes,
	openRecorder,
	type Recorder,
	recordIn,
	recordLongEnough,
	refuse,
	settle,
	shownPhases,
	startIn,
	useRecorderClock,
	waitForTheReason,
} from "./voice-recording-test-helpers";
import {
	FULL_LOUDNESS_RMS,
	PRESS_PAUSE_MS,
	VoiceRecording,
} from "./voice-recording.svelte";

let recorder: Recorder;

useRecorderClock();

beforeEach(() => {
	playHaptic.mockReset();
	recorder = openRecorder();
});

describe.each(modes)("starting in %s mode", (mode) => {
	it("shows nothing until the microphone is ready", async () => {
		await startIn({ recorder, mode });
		expect(recorder.recording.phase).toBe("starting");
		expect(recorder.recording.showing).toBe(false);
		expect(recorder.haptic).not.toHaveBeenCalled();
		expect(recorder.calls.begin).toEqual([]);
	});

	it("shows the recording once the microphone is ready", async () => {
		await startIn({ recorder, mode });
		await answerReady(recorder);
		expect(recorder.recording.phase).toBe(shownPhases[mode]);
		expect(recorder.recording.showing).toBe(true);
	});

	it("plays one haptic, then begins to keep the sound", async () => {
		await startIn({ recorder, mode });
		await answerReady(recorder);
		expect(recorder.order).toEqual(["start", "haptic", "begin"]);
		expect(last(recorder.calls.begin).attempt).toBe(attemptOf(recorder));
	});

	it("renders the recording before it begins", async () => {
		const seen: string[] = [];
		const stop = $effect.root(() => {
			$effect(() => {
				seen.push(`${recorder.recording.phase} rendered`);
			});
		});
		flushSync();
		recorder.bridge.beginVoice = (attempt) => {
			seen.push("begin");
			const answer = Promise.withResolvers<boolean>();
			recorder.calls.begin.push({ attempt, answer });
			return answer.promise;
		};
		await startIn({ recorder, mode });
		await answerReady(recorder);
		stop();
		expect(seen.at(-1)).toBe("begin");
		expect(seen.at(-2)).toBe(`${shownPhases[mode]} rendered`);
	});

	it("ends as failed when nothing is being kept", async () => {
		await startIn({ recorder, mode });
		await answerReady(recorder);
		await acknowledgeBegin({ recorder, begun: false });
		expect(recorder.recording.phase).toBe("idle");
		expect(recorder.recording.ending).toBe("discarded");
		expect(recorder.bridge.cancelVoice).toHaveBeenCalledWith(
			attemptOf(recorder),
		);
		await waitForTheReason();
		expect(recorder.toasts.showProblem.mock.calls).toEqual([["failed"]]);
	});

	it("ends as failed when beginning throws", async () => {
		await startIn({ recorder, mode });
		await answerReady(recorder);
		last(recorder.calls.begin).answer.reject(new Error("ipc"));
		await waitForTheReason();
		expect(recorder.recording.phase).toBe("idle");
		expect(recorder.toasts.showProblem.mock.calls).toEqual([["failed"]]);
	});

	it("reports a start that throws", async () => {
		await startIn({ recorder, mode });
		last(recorder.calls.start).answer.reject(new Error("ipc"));
		await settle();
		expect(recorder.recording.phase).toBe("idle");
		expect(recorder.recording.ending).toBeNull();
		expect(recorder.toasts.showProblem.mock.calls).toEqual([
			["startFailed"],
		]);
		expect(recorder.bridge.cancelVoice.mock.calls).toEqual([
			[attemptOf(recorder)],
		]);
	});

	it("keeps only one session at a time", async () => {
		await startIn({ recorder, mode });
		await answerReady(recorder);
		await startIn({ recorder, mode: "hold" });
		await startIn({ recorder, mode: "locked" });
		expect(recorder.calls.start).toHaveLength(1);
		expect(recorder.recording.phase).toBe(shownPhases[mode]);
		expect(recorder.bridge.cancelVoice).not.toHaveBeenCalled();
	});

	it.each(modes)(
		"gives up when pressed in %s mode before the microphone answers",
		async (again) => {
			await startIn({ recorder, mode });
			await startIn({ recorder, mode: again });
			expect(recorder.calls.start).toHaveLength(1);
			expect(recorder.recording.phase).toBe("idle");
			expect(recorder.bridge.cancelVoice.mock.calls).toEqual([
				[attemptOf(recorder)],
			]);
			await answerReady(recorder);
			expect(recorder.recording.phase).toBe("idle");
			expect(recorder.calls.begin).toEqual([]);
		},
	);

	it("starts afresh with the press after the one that gave up", async () => {
		await startIn({ recorder, mode });
		await startIn({ recorder, mode });
		await recordIn({ recorder, mode });
		expect(recorder.calls.start).toHaveLength(2);
		expect(recorder.recording.phase).toBe(shownPhases[mode]);
	});

	it("cancels the recording of another composer", async () => {
		const other = openRecorder();
		await recordIn({ recorder: other, mode: "locked" });
		await startIn({ recorder, mode });
		expect(other.recording.phase).toBe("idle");
		expect(other.recording.ending).toBe("discarded");
		expect(other.bridge.cancelVoice).toHaveBeenCalledWith(attemptOf(other));
	});
});

describe("every attempt", () => {
	it("has a name of its own", async () => {
		await startIn({ recorder, mode: "hold" });
		const first = attemptOf(recorder);
		recorder.recording.cancel();
		await startIn({ recorder, mode: "hold" });
		expect(attemptOf(recorder)).not.toBe(first);
		expect(attemptOf(recorder)).toMatch(/^[\da-f]{8}(-[\da-f]{4}){3}-/);
	});

	it("that is over ignores a late ready", async () => {
		await startIn({ recorder, mode: "hold" });
		const first = last(recorder.calls.start);
		recorder.recording.cancel();
		await startIn({ recorder, mode: "locked" });
		first.answer.resolve({ kind: "ready" });
		await settle();
		expect(recorder.recording.phase).toBe("starting");
		expect(recorder.haptic).not.toHaveBeenCalled();
	});

	it("that is over leaves the current one alone when refused late", async () => {
		await startIn({ recorder, mode: "hold" });
		const first = last(recorder.calls.start);
		recorder.recording.cancel();
		await recordIn({ recorder, mode: "locked" });
		first.answer.resolve({ kind: "refused", reason: "busy" });
		await settle();
		expect(recorder.recording.phase).toBe("locked");
		expect(recorder.toasts.showProblem.mock.calls).toEqual([["busy"]]);
	});
});

describe("the loudness", () => {
	const level = (rms: number) =>
		emit({ recorder, event: { type: "level", rms } });

	it("follows how loud the recorder hears it, full from a raised voice on", async () => {
		await recordIn({ recorder, mode: "hold" });
		const heard: number[] = [];

		for (const rms of [0, 900, FULL_LOUDNESS_RMS, 32_768, 1800]) {
			await level(rms);
			heard.push(recorder.recording.loudness);
		}

		expect(heard).toEqual([0, 0.25, 1, 1, 0.5]);
	});

	it.each([
		["sent", () => recorder.recording.send()],
		["dismissed", () => recorder.recording.dismiss()],
		["interrupted", () => recorder.recording.interrupt()],
	])("falls silent once it is %s", async (_how, end) => {
		await recordLongEnough({ recorder, mode: "locked" });
		await level(1800);

		end();
		expect(recorder.recording.loudness).toBe(0);
		await level(1800);

		expect(recorder.recording.loudness).toBe(0);
	});

	it("is none before the recording shows", async () => {
		await startIn({ recorder, mode: "hold" });
		await level(1800);

		expect(recorder.recording.loudness).toBe(0);
	});

	it("starts silent for the next recording", async () => {
		await recordLongEnough({ recorder, mode: "locked" });
		await level(1800);
		recorder.recording.dismiss();
		await vi.advanceTimersByTimeAsync(PRESS_PAUSE_MS);

		await recordIn({ recorder, mode: "locked" });

		expect(recorder.recording.loudness).toBe(0);
	});

	it("belongs to the recording that is shown", async () => {
		await recordLongEnough({ recorder, mode: "locked" });
		const { onEvent } = last(recorder.calls.start);
		recorder.recording.dismiss();
		await vi.advanceTimersByTimeAsync(PRESS_PAUSE_MS);
		await recordIn({ recorder, mode: "locked" });

		onEvent({ type: "level", rms: 1800 });

		expect(recorder.recording.loudness).toBe(0);
	});
});

describe("the haptic", () => {
	it("is a tap by default", async () => {
		const bare = new VoiceRecording({
			bridge: recorder.bridge,
			sendMessages: () => {},
			toasts: recorder.toasts,
		});
		void bare.start({ mode: "locked" });
		await settle();
		await answerReady(recorder);
		expect(playHaptic.mock.calls).toEqual([["tap"]]);
		bare.destroy();
	});

	it.each(["hold", "locked"] as const)(
		"confirms that a recording in %s is dismissed, once it is discarded",
		async (mode) => {
			await recordIn({ recorder, mode });
			recorder.order.length = 0;

			recorder.recording.dismiss();
			recorder.recording.dismiss();

			expect(recorder.order).toEqual(["cancel", "haptic"]);
		},
	);

	it("stays quiet when nothing was recording yet", async () => {
		await startIn({ recorder, mode: "locked" });
		recorder.recording.dismiss();

		expect(recorder.haptic).not.toHaveBeenCalled();
		expect(recorder.bridge.cancelVoice).toHaveBeenCalledOnce();
	});

	it.each([
		["the recording is too short", () => recorder.recording.send()],
		["it is interrupted", () => recorder.recording.interrupt()],
		["the screen takes it away", () => recorder.recording.cancel()],
		["the composer goes away", () => recorder.recording.destroy()],
	])("stays quiet when %s", async (_, end) => {
		await recordIn({ recorder, mode: "locked" });
		recorder.haptic.mockClear();

		end();

		expect(recorder.bridge.cancelVoice).toHaveBeenCalledOnce();
		expect(recorder.haptic).not.toHaveBeenCalled();
	});
});

const refusals: Record<VoiceRefusal, VoiceProblem | null> = {
	permissionGranted: null,
	permissionDeclined: null,
	permissionBlocked: "permissionBlocked",
	noMicrophone: "noMicrophone",
	muted: "muted",
	busy: "busy",
	hidden: null,
	canceled: null,
	signedOut: null,
	failed: "startFailed",
};

describe.each(Object.entries(refusals))("the refusal %s", (name, problem) => {
	const reason = name as VoiceRefusal;
	const toasts = problem === null ? [] : [[problem]];

	it(`shows ${problem ?? "no"} toast and no recording`, async () => {
		await startIn({ recorder, mode: "locked" });
		await refuse({ recorder, reason });
		expect(recorder.recording.phase).toBe("idle");
		expect(recorder.recording.ending).toBeNull();
		expect(recorder.haptic).not.toHaveBeenCalled();
		expect(recorder.toasts.showProblem.mock.calls).toEqual(toasts);
	});

	it(`shows ${problem ?? "no"} toast after the finger is lifted`, async () => {
		await startIn({ recorder, mode: "hold" });
		recorder.recording.release();
		await refuse({ recorder, reason });
		expect(recorder.toasts.showProblem.mock.calls).toEqual(toasts);
	});

	it(`shows ${problem ?? "no"} toast after the touch is taken away`, async () => {
		await startIn({ recorder, mode: "hold" });
		recorder.recording.interrupt();
		expect(recorder.recording.phase).toBe("idle");
		expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
		await refuse({ recorder, reason });
		expect(recorder.recording.ending).toBeNull();
		expect(recorder.toasts.showProblem.mock.calls).toEqual(toasts);
	});

	it("shows no toast once the composer is gone", async () => {
		await startIn({ recorder, mode: "hold" });
		recorder.recording.destroy();
		await refuse({ recorder, reason });
		expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
	});

	it("starts nothing by itself", async () => {
		await startIn({ recorder, mode: "locked" });
		await refuse({ recorder, reason });
		await vi.advanceTimersByTimeAsync(10_000);
		expect(recorder.calls.start).toHaveLength(1);
	});

	it("lets the next gesture start", async () => {
		await startIn({ recorder, mode: "locked" });
		await refuse({ recorder, reason });
		await startIn({ recorder, mode: "locked" });
		await answerReady(recorder);
		expect(recorder.recording.phase).toBe("locked");
	});
});

describe("letting go before the microphone is ready", () => {
	beforeEach(async () => {
		await startIn({ recorder, mode: "hold" });
		recorder.recording.release();
	});

	it("cancels the attempt at once", () => {
		expect(recorder.recording.phase).toBe("idle");
		expect(recorder.recording.ending).toBeNull();
		expect(recorder.bridge.cancelVoice.mock.calls).toEqual([
			[attemptOf(recorder)],
		]);
	});

	it("never shows the recording when it gets ready after all", async () => {
		await answerReady(recorder);
		expect(recorder.recording.phase).toBe("idle");
		expect(recorder.haptic).not.toHaveBeenCalled();
		expect(recorder.calls.begin).toEqual([]);
		expect(recorder.bridge.cancelVoice).toHaveBeenLastCalledWith(
			attemptOf(recorder),
		);
	});
});

describe("a tap", () => {
	it("keeps starting after the finger is lifted", async () => {
		await startIn({ recorder, mode: "locked" });
		recorder.recording.release();
		await answerReady(recorder);
		expect(recorder.recording.phase).toBe("locked");
		expect(recorder.bridge.cancelVoice).not.toHaveBeenCalled();
	});
});

describe("the stopwatch", () => {
	it("stands still until the beginning is acknowledged", async () => {
		await startIn({ recorder, mode: "locked" });
		await answerReady(recorder);
		await vi.advanceTimersByTimeAsync(400);
		expect(recorder.recording.elapsedMs).toBe(0);
	});

	it("counts from the acknowledgment", async () => {
		await startIn({ recorder, mode: "locked" });
		await answerReady(recorder);
		await vi.advanceTimersByTimeAsync(400);
		await acknowledgeBegin({ recorder });
		expect(recorder.recording.elapsedMs).toBe(0);
		await vi.advanceTimersByTimeAsync(50);
		expect(recorder.recording.elapsedMs).toBe(50);
		await vi.advanceTimersByTimeAsync(1450);
		expect(recorder.recording.elapsedMs).toBe(1500);
	});

	it("stops with the recording and keeps its last reading", async () => {
		await recordIn({ recorder, mode: "locked" });
		await vi.advanceTimersByTimeAsync(1500);
		recorder.recording.cancel();
		await vi.advanceTimersByTimeAsync(1000);
		expect(recorder.recording.elapsedMs).toBe(1500);
		expect(vi.getTimerCount()).toBe(0);
	});

	it("is back at zero once the recording has left", async () => {
		await recordIn({ recorder, mode: "locked" });
		await vi.advanceTimersByTimeAsync(1500);
		recorder.recording.cancel();
		recorder.recording.exitFinished();
		expect(recorder.recording.elapsedMs).toBe(0);
	});

	it("starts over with the next recording", async () => {
		await recordIn({ recorder, mode: "locked" });
		await vi.advanceTimersByTimeAsync(1500);
		recorder.recording.cancel();
		await startIn({ recorder, mode: "locked" });
		expect(recorder.recording.elapsedMs).toBe(0);
	});

	it("never starts when the recording ended before the acknowledgment", async () => {
		await startIn({ recorder, mode: "locked" });
		await answerReady(recorder);
		recorder.recording.cancel();
		await acknowledgeBegin({ recorder });
		expect(vi.getTimerCount()).toBe(0);
	});
});

describe("locking", () => {
	it("switches from hold-to-talk with a second haptic", async () => {
		await recordIn({ recorder, mode: "hold" });
		recorder.recording.lock();
		expect(recorder.recording.phase).toBe("locked");
		expect(recorder.haptic).toHaveBeenCalledTimes(2);
	});

	it("keeps recording when the finger is lifted", async () => {
		await recordIn({ recorder, mode: "hold" });
		recorder.recording.lock();
		recorder.recording.release();
		expect(recorder.recording.phase).toBe("locked");
		expect(recorder.calls.finish).toEqual([]);
	});

	it("happens once", async () => {
		await recordIn({ recorder, mode: "hold" });
		recorder.recording.lock();
		recorder.recording.lock();
		expect(recorder.haptic).toHaveBeenCalledTimes(2);
	});

	it("does nothing to a locked recording", async () => {
		await recordIn({ recorder, mode: "locked" });
		recorder.recording.lock();
		expect(recorder.haptic).toHaveBeenCalledTimes(1);
	});

	it("does nothing without a recording", () => {
		recorder.recording.lock();
		expect(recorder.recording.phase).toBe("idle");
		expect(recorder.haptic).not.toHaveBeenCalled();
	});

	it("before the microphone is ready shows it locked with one haptic", async () => {
		await startIn({ recorder, mode: "hold" });
		recorder.recording.lock();
		recorder.recording.release();
		expect(recorder.recording.phase).toBe("starting");
		expect(recorder.haptic).not.toHaveBeenCalled();
		await answerReady(recorder);
		expect(recorder.recording.phase).toBe("locked");
		expect(recorder.haptic).toHaveBeenCalledTimes(1);
	});

	it("does not bring back a recording that was just sent", async () => {
		await recordLongEnough({ recorder, mode: "hold" });
		recorder.recording.release();
		recorder.recording.lock();
		expect(recorder.recording.phase).toBe("idle");
		expect(recorder.haptic).toHaveBeenCalledTimes(2);
	});
});

describe("another press", () => {
	it("is welcome before and while the microphone gets ready", async () => {
		expect(recorder.recording.acceptsPress).toBe(true);
		await startIn({ recorder, mode: "locked" });
		expect(recorder.recording.acceptsPress).toBe(true);
	});

	it.each(modes)(
		"is not welcome while a %s recording shows",
		async (mode) => {
			await recordIn({ recorder, mode });
			expect(recorder.recording.acceptsPress).toBe(false);
		},
	);

	it.each([
		["was sent", () => recorder.recording.send()],
		["was canceled", () => recorder.recording.cancel()],
		["was interrupted", () => recorder.recording.interrupt()],
		[
			"was ended by the recorder",
			() =>
				last(recorder.calls.start).onEvent({
					type: "ended",
					reason: "deviceLost",
				}),
		],
	])(
		"is not welcome right after a recording %s",
		async (_how, end: () => void) => {
			await recordLongEnough({ recorder, mode: "locked" });
			end();
			expect(recorder.recording.phase).toBe("idle");
			expect(recorder.recording.acceptsPress).toBe(false);
			await vi.advanceTimersByTimeAsync(PRESS_PAUSE_MS - 1);
			expect(recorder.recording.acceptsPress).toBe(false);
			await vi.advanceTimersByTimeAsync(1);
			expect(recorder.recording.acceptsPress).toBe(true);
		},
	);

	it("is welcome right after an attempt that never showed", async () => {
		await startIn({ recorder, mode: "locked" });
		recorder.recording.cancel();
		expect(recorder.recording.acceptsPress).toBe(true);
	});
});

describe("what the composer renders", () => {
	it("follows the recording", async () => {
		const phases: string[] = [];
		const stop = $effect.root(() => {
			$effect(() => {
				const { phase, showing, ending } = recorder.recording;
				phases.push(`${phase} ${showing} ${ending}`);
			});
		});
		flushSync();
		await recordIn({ recorder, mode: "hold" });
		recorder.recording.lock();
		await tick();
		recorder.recording.cancel();
		await tick();
		recorder.recording.exitFinished();
		await tick();
		stop();
		expect(phases).toEqual([
			"idle false null",
			"starting false null",
			"holding true null",
			"locked true null",
			"idle false discarded",
			"idle false null",
		]);
	});
});

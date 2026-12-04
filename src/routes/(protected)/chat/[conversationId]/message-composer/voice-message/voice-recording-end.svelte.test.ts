import { beforeEach, describe, expect, it, vi } from "vitest";

const { signOutReleases, cancelEveryVoice } = vi.hoisted(() => ({
	signOutReleases: [] as (() => Promise<void>)[],
	cancelEveryVoice: vi.fn<(attempt: string | null) => Promise<void>>(),
}));

vi.mock("#lib/api/sign-out.ts", () => ({
	onSignOut: (release: () => Promise<void>) => signOutReleases.push(release),
}));
vi.mock("#lib/haptics.ts", () => ({ playHaptic: vi.fn() }));
vi.mock("#lib/platform/voice-recorder.ts", () => ({
	startVoice: vi.fn(),
	beginVoice: vi.fn(),
	finishVoice: vi.fn(),
	uploadVoice: vi.fn(),
	cancelVoice: cancelEveryVoice,
	answerVoicePing: vi.fn(),
}));
vi.mock("./voice-message-toasts", () => ({ voiceMessageToasts: {} }));

import type { VoiceEnd, VoiceEvent } from "#lib/platform/voice-recorder.ts";
import type { VoiceProblem } from "./voice-message-toasts";
import {
	acknowledgeBegin,
	answerFinish,
	answerReady,
	attemptOf,
	draftOf,
	emit,
	last,
	LONG_ENOUGH,
	modes,
	openRecorder,
	outboundOf,
	type Recorder,
	recordIn,
	recordLongEnough,
	refuse,
	settle,
	shownPhases,
	startIn,
	UPLOADED,
	useRecorderClock,
	waitForTheReason,
} from "./voice-recording-test-helpers";
import { PING_PATIENCE_MS } from "./voice-recording.svelte";

let recorder: Recorder;

useRecorderClock();

beforeEach(() => {
	cancelEveryVoice.mockReset();
	cancelEveryVoice.mockResolvedValue(undefined);
	recorder = openRecorder();
});

const waysToCancel = [
	{ way: "canceling", stop: () => recorder.recording.cancel() },
	{ way: "destroying", stop: () => recorder.recording.destroy() },
	{
		way: "signing out",
		stop: () => {
			for (const release of signOutReleases) void release();
		},
	},
];

describe.each(waysToCancel)("$way", ({ stop }) => {
	const expectDiscarded = () =>
		expect(recorder.bridge.cancelVoice).toHaveBeenCalledWith(
			attemptOf(recorder),
		);

	it("does nothing without a recording", () => {
		stop();
		expect(recorder.bridge.cancelVoice).not.toHaveBeenCalled();
		expect(recorder.recording.ending).toBeNull();
	});

	it("stops the recorder before the UI goes away", async () => {
		await recordIn({ recorder, mode: "hold" });
		const phases: string[] = [];
		recorder.bridge.cancelVoice.mockImplementation(() => {
			phases.push(recorder.recording.phase);
			return Promise.resolve();
		});
		stop();
		expect(phases).toEqual(["holding"]);
	});

	it("while starting shows nothing, now or later", async () => {
		await startIn({ recorder, mode: "locked" });
		stop();
		expect(recorder.recording.phase).toBe("idle");
		expectDiscarded();
		await answerReady(recorder);
		expect(recorder.recording.phase).toBe("idle");
		expect(recorder.recording.ending).toBeNull();
		expect(recorder.calls.begin).toEqual([]);
	});

	it.each(modes)("hides a %s recording at once", async (mode) => {
		await recordIn({ recorder, mode });
		stop();
		expect(recorder.recording.phase).toBe("idle");
		expect(recorder.recording.ending).toBe("discarded");
		expectDiscarded();
		expect(recorder.sent).not.toHaveBeenCalled();
		expect(recorder.calls.finish).toEqual([]);
	});

	it("before the beginning is rendered never begins", async () => {
		await startIn({ recorder, mode: "locked" });
		last(recorder.calls.start).answer.resolve({ kind: "ready" });
		while (recorder.recording.phase === "starting") await Promise.resolve();
		stop();
		await settle();
		expect(recorder.calls.begin).toEqual([]);
		expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
	});

	it.each([true, false])(
		"before the beginning is acknowledged stays over (%j)",
		async (begun) => {
			await startIn({ recorder, mode: "locked" });
			await answerReady(recorder);
			stop();
			await acknowledgeBegin({ recorder, begun });
			expect(recorder.recording.phase).toBe("idle");
			expect(recorder.recording.ending).toBe("discarded");
			expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
		},
	);

	it("discards once", async () => {
		await recordIn({ recorder, mode: "locked" });
		stop();
		stop();
		recorder.recording.cancel();
		expect(recorder.bridge.cancelVoice).toHaveBeenCalledTimes(1);
	});

	it("shows no toast", async () => {
		await recordIn({ recorder, mode: "locked" });
		stop();
		await settle();
		expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
	});

	it("leaves nothing waiting or listening", async () => {
		await recordIn({ recorder, mode: "locked" });
		stop();
		expect(vi.getTimerCount()).toBe(0);
		document.dispatchEvent(new Event("visibilitychange"));
		expect(recorder.calls.pong).toEqual([]);
	});
});

describe("interrupting", () => {
	it.each(modes)("discards a %s recording and says so", async (mode) => {
		await recordIn({ recorder, mode });
		recorder.recording.interrupt();
		expect(recorder.recording.phase).toBe("idle");
		expect(recorder.recording.ending).toBe("discarded");
		expect(recorder.bridge.cancelVoice.mock.calls).toEqual([
			[attemptOf(recorder)],
		]);
		expect(recorder.sent).not.toHaveBeenCalled();
		expect(recorder.toasts.showProblem.mock.calls).toEqual([
			["interrupted"],
		]);
	});

	it.each(modes)("says nothing about a %s start", async (mode) => {
		await startIn({ recorder, mode });
		recorder.recording.interrupt();
		await answerReady(recorder);
		expect(recorder.recording.phase).toBe("idle");
		expect(recorder.bridge.cancelVoice).toHaveBeenCalledWith(
			attemptOf(recorder),
		);
		expect(recorder.calls.begin).toEqual([]);
		expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
	});

	it("does nothing without a recording", () => {
		recorder.recording.interrupt();
		expect(recorder.bridge.cancelVoice).not.toHaveBeenCalled();
		expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
	});

	it("still speaks up when the composer goes away right after", async () => {
		await recordIn({ recorder, mode: "locked" });
		recorder.recording.interrupt();
		recorder.recording.destroy();
		expect(recorder.bridge.cancelVoice).toHaveBeenCalledTimes(1);
		expect(recorder.toasts.showProblem.mock.calls).toEqual([
			["interrupted"],
		]);
	});

	it("speaks up once before the beginning is acknowledged", async () => {
		await startIn({ recorder, mode: "hold" });
		await answerReady(recorder);
		recorder.recording.interrupt();
		await acknowledgeBegin({ recorder, begun: false });
		await waitForTheReason();
		expect(recorder.toasts.showProblem.mock.calls).toEqual([
			["interrupted"],
		]);
	});
});

describe("canceling", () => {
	it("survives a recorder that cannot be reached", async () => {
		recorder.bridge.cancelVoice.mockRejectedValue(new Error("ipc"));
		await recordIn({ recorder, mode: "locked" });
		recorder.recording.cancel();
		await settle();
		expect(recorder.recording.phase).toBe("idle");
		expect(console.error).toHaveBeenCalled();
	});
});

describe("a destroyed recording", () => {
	it("starts nothing", async () => {
		recorder.recording.destroy();
		await startIn({ recorder, mode: "locked" });
		expect(recorder.calls.start).toEqual([]);
		expect(recorder.recording.phase).toBe("idle");
	});
});

describe("signing out", () => {
	it("discards every recording without waiting for it", async () => {
		const never = Promise.withResolvers<void>();
		cancelEveryVoice.mockReturnValue(never.promise);
		await Promise.all(signOutReleases.map((release) => release()));
		expect(signOutReleases).toHaveLength(1);
		expect(cancelEveryVoice.mock.calls).toEqual([[null]]);
	});

	const signOut = () =>
		Promise.all(signOutReleases.map((release) => release()));

	it.each([LONG_ENOUGH, null])(
		"discards a message that finishes with %j without a word",
		async (finished) => {
			await recordLongEnough({ recorder, mode: "locked" });
			recorder.recording.send();
			await signOut();
			expect(recorder.bridge.cancelVoice.mock.calls).toEqual([
				[attemptOf(recorder)],
			]);
			const failed = expect(outboundOf(recorder)).rejects.toThrow();
			await answerFinish({ recorder, finished });
			await waitForTheReason();
			await failed;
			expect(recorder.calls.upload).toEqual([]);
			expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
			expect(recorder.toasts.showSendFailure).not.toHaveBeenCalled();
		},
	);

	it.each([
		["succeeds", UPLOADED],
		["fails", null],
	])(
		"sends no message whose upload %s afterwards and says nothing",
		async (_how, uploaded) => {
			await recordLongEnough({ recorder, mode: "locked" });
			recorder.recording.send();
			await answerFinish({ recorder, finished: LONG_ENOUGH });
			await signOut();
			const failed = expect(outboundOf(recorder)).rejects.toThrow();
			const { answer } = last(recorder.calls.upload);
			if (uploaded === null) answer.reject(new Error("gone"));
			else answer.resolve(uploaded);
			await failed;
			expect(recorder.toasts.showSendFailure).not.toHaveBeenCalled();
		},
	);

	it("leaves a message alone that the server already has", async () => {
		await recordLongEnough({ recorder, mode: "locked" });
		recorder.recording.send();
		await answerFinish({ recorder, finished: LONG_ENOUGH });
		last(recorder.calls.upload).answer.resolve(UPLOADED);
		await settle();
		await signOut();
		expect(recorder.bridge.cancelVoice).not.toHaveBeenCalled();
		expect(recorder.toasts.showSendFailure).not.toHaveBeenCalled();
	});

	it("wipes the recording kept for a message that failed", async () => {
		await recordLongEnough({ recorder, mode: "locked" });
		recorder.recording.send();
		await answerFinish({ recorder, finished: LONG_ENOUGH });
		last(recorder.calls.upload).answer.reject(new Error("offline"));
		await settle();
		expect(recorder.bridge.cancelVoice).not.toHaveBeenCalled();
		await signOut();
		expect(recorder.bridge.cancelVoice.mock.calls).toEqual([
			[attemptOf(recorder)],
		]);
		expect(draftOf(recorder).retryable?.()).toBe(false);
	});

	it("reaches a message whose composer is long gone", async () => {
		await recordLongEnough({ recorder, mode: "locked" });
		recorder.recording.send();
		recorder.recording.destroy();
		await recordIn({ recorder: openRecorder(), mode: "locked" });
		await signOut();
		expect(recorder.bridge.cancelVoice).toHaveBeenCalledWith(
			attemptOf(recorder),
		);
	});
});

describe("the exit", () => {
	it("is over once the animation finished", async () => {
		await recordLongEnough({ recorder, mode: "locked" });
		recorder.recording.send();
		recorder.recording.exitFinished();
		expect(recorder.recording.ending).toBeNull();
	});

	it("is cut short by the next recording", async () => {
		await recordIn({ recorder, mode: "locked" });
		recorder.recording.cancel();
		await startIn({ recorder, mode: "locked" });
		expect(recorder.recording.ending).toBeNull();
	});

	it("that finishes late leaves the next recording alone", async () => {
		await recordIn({ recorder, mode: "locked" });
		recorder.recording.cancel();
		await recordIn({ recorder, mode: "locked" });
		await vi.advanceTimersByTimeAsync(500);
		recorder.recording.exitFinished();
		expect(recorder.recording.phase).toBe("locked");
		expect(recorder.recording.elapsedMs).toBe(500);
	});
});

const endings: Record<VoiceEnd, VoiceProblem | null> = {
	deviceLost: "deviceLost",
	interrupted: "interrupted",
	silenced: "silenced",
	hidden: "hidden",
	signedOut: null,
	unresponsive: "failed",
	closed: null,
	failed: "failed",
};

describe.each(Object.entries(endings))("ending as %s", (name, problem) => {
	const ended: VoiceEvent = { type: "ended", reason: name as VoiceEnd };
	const toasts = problem === null ? [] : [[problem]];

	it.each(modes)(
		`hides a %s recording with ${problem ?? "no"} toast`,
		async (mode) => {
			await recordIn({ recorder, mode });
			await emit({ recorder, event: ended });
			expect(recorder.recording.phase).toBe("idle");
			expect(recorder.recording.ending).toBe("discarded");
			expect(recorder.sent).not.toHaveBeenCalled();
			expect(recorder.toasts.showProblem.mock.calls).toEqual(toasts);
		},
	);

	it("before the microphone is ready is reported once", async () => {
		await startIn({ recorder, mode: "locked" });
		await emit({ recorder, event: ended });
		expect(recorder.recording.phase).toBe("idle");
		await refuse({ recorder, reason: "failed" });
		expect(recorder.recording.ending).toBeNull();
		expect(recorder.toasts.showProblem.mock.calls).toEqual(toasts);
	});

	it("before a ready answer never shows the recording", async () => {
		await startIn({ recorder, mode: "locked" });
		await emit({ recorder, event: ended });
		await answerReady(recorder);
		expect(recorder.recording.phase).toBe("idle");
		expect(recorder.calls.begin).toEqual([]);
	});

	it("while finishing explains why nothing was sent", async () => {
		await recordLongEnough({ recorder, mode: "locked" });
		recorder.recording.send();
		await emit({ recorder, event: ended });
		await answerFinish({ recorder, finished: null });
		expect(recorder.recording.ending).toBe("sent");
		expect(recorder.toasts.showProblem.mock.calls).toEqual(toasts);
		await waitForTheReason();
		expect(recorder.toasts.showProblem.mock.calls).toEqual(toasts);
	});

	it("right after nothing was finished still explains it", async () => {
		await recordLongEnough({ recorder, mode: "locked" });
		recorder.recording.send();
		recorder.recording.destroy();
		await answerFinish({ recorder, finished: null });
		expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
		await emit({ recorder, event: ended });
		await waitForTheReason();
		expect(recorder.toasts.showProblem.mock.calls).toEqual(toasts);
	});

	it("while finishing does not stop a recording that was kept", async () => {
		await recordLongEnough({ recorder, mode: "locked" });
		recorder.recording.send();
		await emit({ recorder, event: ended });
		await answerFinish({ recorder, finished: LONG_ENOUGH });
		expect(recorder.calls.upload).toHaveLength(1);
		expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
	});

	it("right after a ping was answered with over explains it", async () => {
		await recordIn({ recorder, mode: "locked" });
		await emit({ recorder, event: { type: "ping" } });
		last(recorder.calls.pong).answer.resolve("over");
		await settle();
		expect(recorder.recording.phase).toBe("idle");
		expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
		await emit({ recorder, event: ended });
		await waitForTheReason();
		expect(recorder.toasts.showProblem.mock.calls).toEqual(toasts);
	});

	it("right after a beginning that failed explains it", async () => {
		await startIn({ recorder, mode: "hold" });
		await answerReady(recorder);
		await acknowledgeBegin({ recorder, begun: false });
		expect(recorder.recording.phase).toBe("idle");
		expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
		await emit({ recorder, event: ended });
		expect(recorder.toasts.showProblem.mock.calls).toEqual(toasts);
		expect(vi.getTimerCount()).toBe(0);
	});

	it("is ignored after the recording was canceled", async () => {
		await recordIn({ recorder, mode: "locked" });
		recorder.recording.cancel();
		await emit({ recorder, event: ended });
		expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
	});

	it("is ignored after the composer is gone", async () => {
		await recordIn({ recorder, mode: "locked" });
		recorder.recording.destroy();
		await emit({ recorder, event: ended });
		expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
	});

	it("of an earlier attempt leaves the current one alone", async () => {
		await recordIn({ recorder, mode: "locked" });
		const earlier = last(recorder.calls.start);
		recorder.recording.cancel();
		await recordIn({ recorder, mode: "locked" });
		earlier.onEvent(ended);
		expect(recorder.recording.phase).toBe("locked");
	});
});

describe("a message that ended twice", () => {
	it("is explained by what happened first", async () => {
		await recordLongEnough({ recorder, mode: "locked" });
		recorder.recording.send();
		for (const reason of ["deviceLost", "closed"] as const)
			await emit({ recorder, event: { type: "ended", reason } });
		await answerFinish({ recorder, finished: null });
		expect(recorder.toasts.showProblem.mock.calls).toEqual([
			["deviceLost"],
		]);
	});
});

describe("a ping", () => {
	const pings = () =>
		recorder.calls.pong.map(({ attempt, showing }) => ({
			attempt,
			showing,
		}));

	it.each(modes)("is answered while a %s recording shows", async (mode) => {
		await recordIn({ recorder, mode });
		await emit({ recorder, event: { type: "ping" } });
		expect(pings()).toEqual([
			{ attempt: attemptOf(recorder), showing: true },
		]);
		last(recorder.calls.pong).answer.resolve("recording");
		await settle();
		expect(recorder.recording.phase).toBe(shownPhases[mode]);
	});

	it("that turns out to come from nowhere hides the recording", async () => {
		await recordIn({ recorder, mode: "locked" });
		await emit({ recorder, event: { type: "ping" } });
		last(recorder.calls.pong).answer.resolve("over");
		await settle();
		expect(recorder.recording.phase).toBe("idle");
		expect(recorder.recording.ending).toBe("discarded");
		expect(recorder.bridge.cancelVoice).toHaveBeenCalledWith(
			attemptOf(recorder),
		);
		await waitForTheReason();
		expect(recorder.toasts.showProblem.mock.calls).toEqual([["failed"]]);
	});

	it("that cannot be answered hides the recording", async () => {
		await recordIn({ recorder, mode: "locked" });
		await emit({ recorder, event: { type: "ping" } });
		last(recorder.calls.pong).answer.reject(new Error("ipc"));
		await settle();
		expect(recorder.recording.phase).toBe("idle");
		await waitForTheReason();
		expect(recorder.toasts.showProblem.mock.calls).toEqual([["failed"]]);
	});

	it("stops a recording that no longer shows", async () => {
		await recordIn({ recorder, mode: "locked" });
		recorder.recording.cancel();
		await emit({ recorder, event: { type: "ping" } });
		expect(pings()).toEqual([
			{ attempt: attemptOf(recorder), showing: false },
		]);
		last(recorder.calls.pong).answer.resolve("over");
		await settle();
		expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
	});

	it("does not stop a recording that is about to show", async () => {
		await startIn({ recorder, mode: "locked" });
		await emit({ recorder, event: { type: "ping" } });
		expect(pings()).toEqual([]);
	});

	it("does not stop a recording that is being sent", async () => {
		await recordLongEnough({ recorder, mode: "locked" });
		recorder.recording.send();
		await emit({ recorder, event: { type: "ping" } });
		expect(pings()).toEqual([]);
	});

	it("answered late does not stop a recording that is being sent", async () => {
		await recordLongEnough({ recorder, mode: "locked" });
		await emit({ recorder, event: { type: "ping" } });
		recorder.recording.send();
		last(recorder.calls.pong).answer.resolve("over");
		await settle();
		await answerFinish({ recorder, finished: LONG_ENOUGH });
		expect(recorder.calls.upload).toHaveLength(1);
		expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
	});

	it("answered late does not stop the next recording", async () => {
		await recordIn({ recorder, mode: "locked" });
		await emit({ recorder, event: { type: "ping" } });
		recorder.recording.cancel();
		await recordIn({ recorder, mode: "hold" });
		last(recorder.calls.pong).answer.resolve("over");
		await settle();
		expect(recorder.recording.phase).toBe("holding");
	});
});

describe("a recorder that falls silent", () => {
	const asked = () => recorder.calls.pong.map(({ showing }) => showing);

	async function ping() {
		await emit({ recorder, event: { type: "ping" } });
		last(recorder.calls.pong).answer.resolve("recording");
		await settle();
		recorder.calls.pong.length = 0;
	}

	it.each(modes)("is asked whether a %s recording runs", async (mode) => {
		await recordIn({ recorder, mode });
		await vi.advanceTimersByTimeAsync(PING_PATIENCE_MS - 1);
		expect(asked()).toEqual([]);
		await vi.advanceTimersByTimeAsync(1);
		expect(asked()).toEqual([true]);
		expect(last(recorder.calls.pong).attempt).toBe(attemptOf(recorder));
	});

	it("is asked again and again", async () => {
		await recordIn({ recorder, mode: "locked" });
		await vi.advanceTimersByTimeAsync(3 * PING_PATIENCE_MS);
		expect(asked()).toEqual([true, true, true]);
	});

	it("is left alone while it pings", async () => {
		await recordIn({ recorder, mode: "locked" });
		for (let second = 0; second < 30; second += 5) {
			await vi.advanceTimersByTimeAsync(5000);
			expect(asked()).toEqual([]);
			await ping();
		}
		await vi.advanceTimersByTimeAsync(PING_PATIENCE_MS);
		expect(asked()).toEqual([true]);
	});

	it("takes its UI down when it no longer records", async () => {
		await recordIn({ recorder, mode: "locked" });
		await vi.advanceTimersByTimeAsync(PING_PATIENCE_MS);
		last(recorder.calls.pong).answer.resolve("over");
		await settle();
		expect(recorder.recording.phase).toBe("idle");
		expect(recorder.recording.ending).toBe("discarded");
		await waitForTheReason();
		expect(recorder.toasts.showProblem.mock.calls).toEqual([["failed"]]);
		expect(vi.getTimerCount()).toBe(0);
	});

	it("keeps its UI when it still records", async () => {
		await recordIn({ recorder, mode: "locked" });
		await vi.advanceTimersByTimeAsync(PING_PATIENCE_MS);
		last(recorder.calls.pong).answer.resolve("recording");
		await settle();
		expect(recorder.recording.phase).toBe("locked");
	});

	it("is noticed even when the beginning is never answered", async () => {
		await startIn({ recorder, mode: "locked" });
		await answerReady(recorder);
		await vi.advanceTimersByTimeAsync(PING_PATIENCE_MS);
		last(recorder.calls.pong).answer.resolve("over");
		await settle();
		expect(recorder.recording.phase).toBe("idle");
	});

	it("is not expected to ping before it is ready", async () => {
		await startIn({ recorder, mode: "locked" });
		await vi.advanceTimersByTimeAsync(PING_PATIENCE_MS);
		expect(asked()).toEqual([]);
	});

	it.each([
		["visible", [true]],
		["hidden", []],
	] as const)(
		"is asked when the page becomes %s: %j",
		async (visibility, expected) => {
			await recordIn({ recorder, mode: "locked" });
			vi.spyOn(document, "visibilityState", "get").mockReturnValue(
				visibility,
			);
			document.dispatchEvent(new Event("visibilitychange"));
			await settle();
			expect(asked()).toEqual(expected);
		},
	);

	it("is not asked about a message on its way", async () => {
		await recordLongEnough({ recorder, mode: "locked" });
		recorder.recording.send();
		document.dispatchEvent(new Event("visibilitychange"));
		await vi.advanceTimersByTimeAsync(PING_PATIENCE_MS);
		expect(asked()).toEqual([]);
	});
});

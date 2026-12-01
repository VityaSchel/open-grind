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

import type { MessageDraft } from "#lib/model/messaging/messages.ts";
import type { VoiceBridge } from "./voice-recording-bridge";
import {
	ADOPTION_PATIENCE_MS,
	type VoiceComposerBinding,
	VoiceRecordingKeeper,
} from "./voice-recording-keeper.svelte";

const toasts = { showProblem: vi.fn(), showSendFailure: vi.fn() };
const ready = Promise.resolve({ kind: "ready" as const });
const bridge = {
	startVoice: vi.fn(() => ready),
	beginVoice: vi.fn(() => Promise.resolve(true)),
	finishVoice: vi.fn(() => Promise.resolve({ durationMs: 1000 })),
	uploadVoice: vi.fn(),
	cancelVoice: vi.fn(() => Promise.resolve()),
	answerVoicePing: vi.fn(() => Promise.resolve("recording" as const)),
} as unknown as VoiceBridge;

function composer(conversationId: string) {
	const sent: MessageDraft[][] = [];
	const binding: VoiceComposerBinding = {
		conversationId: () => conversationId,
		pressing: () => false,
		sendMessages: (drafts) => {
			sent.push(drafts);
		},
	};
	return { binding, sent };
}

let keeper: VoiceRecordingKeeper;

beforeEach(() => {
	vi.useFakeTimers({ now: 1_800_000_000_000 });
	vi.clearAllMocks();
	keeper = new VoiceRecordingKeeper({
		bridge,
		toasts,
		haptic: () => {},
		now: () => Date.now(),
	});
	return () => {
		keeper.destroy();
		vi.useRealTimers();
	};
});

async function recordIn(conversationId: string) {
	const shown = composer(conversationId);
	const letGo = keeper.hold(shown.binding);
	void keeper.recording.start({ mode: "locked" });
	await vi.advanceTimersByTimeAsync(1000);
	return { ...shown, letGo };
}

describe("a kept recording", () => {
	it("records in the conversation of the composer that holds it", async () => {
		await recordIn("a:1");
		expect(keeper.recording.conversationId).toBe("a:1");
		expect(keeper.recording.phase).toBe("locked");
	});

	it("goes on when the next composer took over before the first let go", async () => {
		const first = await recordIn("a:1");
		const second = composer("a:1");

		keeper.hold(second.binding);
		first.letGo();
		await vi.advanceTimersByTimeAsync(10 * ADOPTION_PATIENCE_MS);

		expect(keeper.recording.phase).toBe("locked");
		expect(bridge.cancelVoice).not.toHaveBeenCalled();
		expect(toasts.showProblem).not.toHaveBeenCalled();
	});

	it("goes on when the next composer takes over within the patience", async () => {
		const first = await recordIn("a:1");

		first.letGo();
		await vi.advanceTimersByTimeAsync(ADOPTION_PATIENCE_MS - 1);
		keeper.hold(composer("a:1").binding);
		await vi.advanceTimersByTimeAsync(10 * ADOPTION_PATIENCE_MS);

		expect(keeper.recording.phase).toBe("locked");
		expect(toasts.showProblem).not.toHaveBeenCalled();
	});

	it("is interrupted when no composer takes it over in time", async () => {
		const first = await recordIn("a:1");

		first.letGo();
		await vi.advanceTimersByTimeAsync(ADOPTION_PATIENCE_MS - 1);
		expect(keeper.recording.phase).toBe("locked");
		await vi.advanceTimersByTimeAsync(1);

		expect(keeper.recording.phase).toBe("idle");
		expect(bridge.cancelVoice).toHaveBeenCalledOnce();
		expect(toasts.showProblem.mock.calls).toEqual([["interrupted"]]);
	});

	it("is sent through the composer that holds it now", async () => {
		const first = await recordIn("a:1");
		const second = composer("a:1");
		keeper.hold(second.binding);
		first.letGo();

		keeper.recording.send();

		expect(first.sent).toEqual([]);
		expect(second.sent).toHaveLength(1);
	});

	it("is not sent to a composer of another conversation", async () => {
		const first = await recordIn("a:1");
		const other = composer("b:2");
		keeper.hold(other.binding);
		first.letGo();

		keeper.recording.send();

		expect(other.sent).toEqual([]);
		expect(keeper.recording.phase).toBe("idle");
		expect(toasts.showProblem.mock.calls).toEqual([["interrupted"]]);
	});

	it("tells whether the composer that holds it is pressed", () => {
		expect(keeper.pressing).toBe(false);
		let pressed = true;
		const letGo = keeper.hold({
			...composer("a:1").binding,
			pressing: () => pressed,
		});
		expect(keeper.pressing).toBe(true);
		pressed = false;
		expect(keeper.pressing).toBe(false);

		letGo();
		pressed = true;
		expect(keeper.pressing).toBe(false);
	});

	it("ignores a composer that lets go twice", async () => {
		const first = await recordIn("a:1");
		const second = composer("a:1");
		const secondLetsGo = keeper.hold(second.binding);
		first.letGo();
		first.letGo();

		await vi.advanceTimersByTimeAsync(10 * ADOPTION_PATIENCE_MS);
		expect(keeper.recording.phase).toBe("locked");

		secondLetsGo();
		await vi.advanceTimersByTimeAsync(ADOPTION_PATIENCE_MS);
		expect(keeper.recording.phase).toBe("idle");
	});

	it("leaves no timer and says nothing once the keeper is gone", async () => {
		const first = await recordIn("a:1");

		keeper.destroy();
		first.letGo();
		expect(vi.getTimerCount()).toBe(0);
		await vi.advanceTimersByTimeAsync(10 * ADOPTION_PATIENCE_MS);

		expect(keeper.recording.phase).toBe("idle");
		expect(toasts.showProblem).not.toHaveBeenCalled();
	});

	it("stops waiting for a composer once the keeper is gone", async () => {
		const first = await recordIn("a:1");
		first.letGo();

		keeper.destroy();

		expect(vi.getTimerCount()).toBe(0);
	});

	it("does not end the next recording for a composer that left in between", async () => {
		const first = await recordIn("a:1");
		keeper.recording.cancel();
		first.letGo();

		await recordIn("b:2");
		await vi.advanceTimersByTimeAsync(10 * ADOPTION_PATIENCE_MS);

		expect(keeper.recording.phase).toBe("locked");
		expect(keeper.recording.conversationId).toBe("b:2");
	});
});

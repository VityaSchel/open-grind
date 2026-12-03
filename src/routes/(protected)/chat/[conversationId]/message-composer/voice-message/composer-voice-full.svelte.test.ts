// @vitest-environment jsdom

import { describe, expect, it, vi } from "vitest";

import { registerModal } from "#lib/platform/modal-presence.svelte.ts";
import { haptics, voice } from "./composer-voice-mocks-test-helpers";
import {
	BAR,
	cancelButton,
	emit,
	expectDiscarded,
	expectInterrupted,
	find,
	holdMicrophone,
	microphone,
	openComposer,
	pressWith,
	RECORDER,
	recorder,
	recordingShown,
	settle,
	shown,
	talk,
	tapMicrophone,
	useComposer,
} from "./composer-voice-test-helpers";
import { CANCEL_DRAG_PX, LOCK_DRAG_PX } from "./voice-drag";
import { fingerOn } from "./voice-gesture-test-helpers";

vi.mock(
	"$app/navigation",
	async () =>
		(await import("./composer-voice-mocks-test-helpers")).navigation,
);
vi.mock(
	"svelte-sonner",
	async () => (await import("./composer-voice-mocks-test-helpers")).sonner,
);
vi.mock(
	"#lib/haptics.ts",
	async () => (await import("./composer-voice-mocks-test-helpers")).haptics,
);
vi.mock(
	"#lib/platform/voice-recorder.ts",
	async () => (await import("./composer-voice-mocks-test-helpers")).voice,
);
vi.mock(
	"#lib/chat/conversations-context.svelte.ts",
	async () =>
		(await import("./composer-voice-mocks-test-helpers"))
			.conversationsContext,
);
vi.mock(
	"../send-media/send-media-offer.svelte",
	async () =>
		(await import("./composer-voice-mocks-test-helpers")).sendMediaOffer,
);
vi.mock(
	"../../conversation-state.svelte",
	async () =>
		(await import("./composer-voice-mocks-test-helpers")).conversationState,
);
vi.mock("../composer-sheets-state.svelte", async (importOriginal) => ({
	...(await importOriginal<
		typeof import("../composer-sheets-state.svelte")
	>()),
	getComposerSheets: (await import("./composer-voice-mocks-test-helpers"))
		.getComposerSheets,
}));
vi.mock(
	"#lib/platform/gesture-exclusion.ts",
	async () => (await import("./composer-voice-mocks-test-helpers")).exclusion,
);
vi.mock("@floating-ui/dom", async (importOriginal) => ({
	...(await importOriginal<typeof import("@floating-ui/dom")>()),
	autoUpdate: () => () => {},
}));

useComposer();

const HINT = '[data-slot="voice-lock-hint"]';

const dot = () => find('[data-slot="voice-recording-dot"]').classList;
const stopwatch = () => find("[role=timer]").textContent.trim();
const status = () =>
	find('[data-slot="message-composer-status"]').textContent.trim();

const starts = [
	["tapped", tapMicrophone],
	["held", holdMicrophone],
] as const;

describe.each(starts)("a full recording that was %s", (_how, start) => {
	async function fill() {
		const composer = openComposer();
		const finger = await start();
		await talk();
		await emit({ type: "limit" });
		return { ...composer, finger };
	}

	it("shows a steady green dot instead of the pulsing red one", async () => {
		openComposer();
		await start();
		expect(dot().contains("recording-dot")).toBe(true);
		expect(dot().contains("bg-red-600")).toBe(true);

		await emit({ type: "limit" });

		expect(dot().contains("bg-green-600")).toBe(true);
		expect(dot().contains("recording-dot")).toBe(false);
		expect(dot().contains("bg-red-600")).toBe(false);
	});

	it("holds the stopwatch at the limit", async () => {
		await fill();
		expect(stopwatch()).toBe("1:05,0");
		await vi.advanceTimersByTimeAsync(5000);
		await settle();
		expect(stopwatch()).toBe("1:05,0");
	});

	it("offers to send and to cancel, with no way to slide", async () => {
		await fill();
		expect(recorder().getAttribute("aria-label")).toBe(
			"Send voice message",
		);
		expect(recorder().getAttribute("aria-hidden")).toBeNull();
		expect(cancelButton().textContent).toContain("Cancel");
		expect(find(BAR).textContent).not.toContain("Slide to cancel");
	});

	it("is neither sent nor discarded by itself", async () => {
		const { onSend } = await fill();
		await vi.advanceTimersByTimeAsync(3_600_000);
		await settle();
		expect(recordingShown()).toBe(true);
		expect(onSend).not.toHaveBeenCalled();
		expect(voice.finishVoice).not.toHaveBeenCalled();
		expect(voice.cancelVoice).not.toHaveBeenCalled();
	});

	it("says that recording stopped", async () => {
		await fill();
		expect(status()).toBe("Recording stopped");
		expect(find(BAR).getAttribute("aria-label")).toBe("Recording stopped");
	});

	it("is sent by the circle", async () => {
		const { onSend, finger } = await fill();
		if (finger) finger.up();
		await settle();

		await pressWith({ target: recorder(), pointerId: 3 });

		expect(onSend).toHaveBeenCalledOnce();
		expect(voice.finishVoice).toHaveBeenCalledOnce();
		expect(shown(RECORDER)).toBe(false);
	});

	it("is discarded by Cancel", async () => {
		const { onSend, finger } = await fill();
		if (finger) finger.up();
		await settle();

		await pressWith({ target: cancelButton(), pointerId: 4 });

		await expectDiscarded();
		expect(onSend).not.toHaveBeenCalled();
	});

	it("is interrupted by what would cover it", async () => {
		await fill();
		const close = registerModal();
		await settle();
		await expectInterrupted();
		close();
	});

	it("does not start another recording from the microphone", async () => {
		const { finger } = await fill();
		if (finger) finger.up();
		await tapMicrophone();
		expect(voice.startVoice).toHaveBeenCalledOnce();
		expect(microphone()).toBeTruthy();
	});
});

describe("a finger that still holds when the recording is full", () => {
	async function fillWhileHolding(move?: { dx?: number; dy?: number }) {
		const composer = openComposer();
		const finger = await holdMicrophone();
		await talk();
		if (move) finger.move(move);
		await settle();
		haptics.playHaptic.mockClear();
		await emit({ type: "limit" });
		return { ...composer, finger };
	}

	it.each([
		["where it was", {}],
		["at the cancel distance", { dx: -CANCEL_DRAG_PX }],
		["at the lock distance", { dy: -LOCK_DRAG_PX }],
	])("may lift %s without a consequence", async (_where, place) => {
		const { finger, onSend } = await fillWhileHolding();

		finger.move(place);
		finger.up(place);
		await settle();

		expect(recordingShown()).toBe(true);
		expect(onSend).not.toHaveBeenCalled();
		expect(voice.cancelVoice).not.toHaveBeenCalled();
		expect(recorder().style.translate).toBe("0px");
	});

	it("sends with its next press", async () => {
		const { finger, onSend } = await fillWhileHolding();
		finger.up();
		await settle();

		const again = fingerOn(recorder());
		again.down();
		again.up();
		await settle();

		expect(onSend).toHaveBeenCalledOnce();
	});

	it("feels it lock once, without the lock hint", async () => {
		await fillWhileHolding({ dy: -(LOCK_DRAG_PX - 20) });

		expect(haptics.playHaptic.mock.calls).toEqual([["tap"]]);
		expect(shown(HINT)).toBe(false);
		await vi.advanceTimersByTimeAsync(2000);
		await settle();
		expect(shown(HINT)).toBe(false);
	});

	it("never sees the hint lock while it leaves", async () => {
		openComposer();
		const finger = await holdMicrophone();
		await talk();
		finger.move({ dy: -(LOCK_DRAG_PX - 20) });
		await settle();
		Element.prototype.animate = () =>
			({ onfinish: null, cancel: () => {} }) as unknown as Animation;

		await emit({ type: "limit" });

		expect(find(HINT).dataset.state).toBe("unlocked");
	});
});

describe("a recording that was locked when it is full", () => {
	it("is not felt again", async () => {
		openComposer();
		await tapMicrophone();
		await talk();
		haptics.playHaptic.mockClear();

		await emit({ type: "limit" });

		expect(haptics.playHaptic).not.toHaveBeenCalled();
	});
});

// @vitest-environment jsdom

import { afterEach, describe, expect, it, vi } from "vitest";

import { haptics, voice } from "./composer-voice-mocks-test-helpers";
import {
	BAR,
	cancelButton,
	emit,
	expectInterrupted,
	find,
	holdMicrophone,
	InstantAnimation,
	openComposer,
	pendingStart,
	pressWith,
	RECORDER,
	recorder,
	recordingShown,
	settle,
	shown,
	talk,
	tapMicrophone,
	toasts,
	useComposer,
} from "./composer-voice-test-helpers";
import { LOCK_DRAG_PX } from "./voice-drag";
import { fingerOn } from "./voice-gesture-test-helpers";
import type { VoiceRecordingKeeper } from "./voice-recording-keeper.svelte";
import { ADOPTION_PATIENCE_MS } from "./voice-recording-keeper.svelte";

const kept = vi.hoisted(() => ({
	keeper: null as VoiceRecordingKeeper | null,
}));

vi.mock("./voice-recording-keeper.svelte", async (importOriginal) => {
	const actual =
		await importOriginal<
			typeof import("./voice-recording-keeper.svelte")
		>();
	return {
		...actual,
		hasVoiceRecordingKeeper: () => true,
		getVoiceRecordingKeeper: () =>
			(kept.keeper ??= new actual.VoiceRecordingKeeper()),
	};
});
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

const stopwatch = () => find("[role=timer]").textContent.trim();

function tap(target: Element): void {
	target.dispatchEvent(
		new MouseEvent("click", { bubbles: true, cancelable: true, detail: 1 }),
	);
}

function swapLayouts(before: ReturnType<typeof openComposer>, options = {}) {
	const after = openComposer(options);
	before.unmount();
	return after;
}

afterEach(() => {
	kept.keeper?.destroy();
	kept.keeper = null;
});

describe("a recording when the layout changes", () => {
	it("goes on locked in the new composer", async () => {
		const first = openComposer();
		await tapMicrophone();
		await talk();
		expect(stopwatch()).toBe("0:00,5");

		const second = swapLayouts(first);
		await settle();
		await vi.advanceTimersByTimeAsync(1000);
		await settle();

		expect(recordingShown()).toBe(true);
		expect(stopwatch()).toBe("0:01,5");
		expect(cancelButton().textContent).toContain("Cancel");
		expect(voice.cancelVoice).not.toHaveBeenCalled();
		expect(toasts()).toEqual([]);

		await pressWith({ target: recorder(), pointerId: 3 });
		expect(first.onSend).not.toHaveBeenCalled();
		expect(second.onSend).toHaveBeenCalledOnce();
	});

	it("that was held becomes locked, with one tap", async () => {
		const first = openComposer();
		const thumb = await holdMicrophone();
		await talk();
		haptics.playHaptic.mockClear();

		swapLayouts(first);
		await settle();
		thumb.up();
		await settle();

		expect(recordingShown()).toBe(true);
		expect(cancelButton().textContent).toContain("Cancel");
		expect(find(BAR).textContent).not.toContain("Slide to cancel");
		expect(haptics.playHaptic.mock.calls).toEqual([["tap"]]);
		expect(voice.finishVoice).not.toHaveBeenCalled();
		expect(voice.cancelVoice).not.toHaveBeenCalled();
		expect(shown('[data-slot="voice-lock-hint"]')).toBe(false);
	});

	it("ignores the click that follows the lift of the finger that held it", async () => {
		const first = openComposer();
		await holdMicrophone();
		await talk();
		swapLayouts(first);
		await settle();
		const elsewhere = document.createElement("a");
		const followed = vi.fn();
		elsewhere.addEventListener("click", followed);
		document.body.append(elsewhere);

		fingerOn(document.body).up();
		tap(elsewhere);
		await settle();

		expect(followed).not.toHaveBeenCalled();
		expect(recordingShown()).toBe(true);
		tap(elsewhere);
		expect(followed).toHaveBeenCalledOnce();
		elsewhere.remove();
	});

	it("lets the clicks after it through once the composer is gone", async () => {
		const first = openComposer();
		await holdMicrophone();
		await talk();
		const second = swapLayouts(first);
		await settle();
		const third = swapLayouts(second);
		await settle();
		third.unmount();
		const elsewhere = document.createElement("a");
		const followed = vi.fn();
		elsewhere.addEventListener("click", followed);
		document.body.append(elsewhere);

		fingerOn(document.body).up();
		tap(elsewhere);

		expect(followed).toHaveBeenCalledOnce();
		elsewhere.remove();
	});

	it("does not grow a circle that is already leaving with its message", async () => {
		const first = openComposer();
		await tapMicrophone();
		await talk();
		const played: Keyframe[][] = [];
		Element.prototype.animate = function (keyframes) {
			if (this.closest(RECORDER)) played.push(keyframes as Keyframe[]);
			return { onfinish: null, cancel: () => {} } as unknown as Animation;
		};
		await pressWith({ target: recorder(), pointerId: 3 });
		played.length = 0;

		swapLayouts(first);
		await settle();

		expect(shown(RECORDER)).toBe(true);
		expect(
			played.filter(([first]) => first?.scale && !first.translate),
		).toEqual([]);
	});

	it("leaves the menus of a recording that was only tapped alone", async () => {
		const first = openComposer();
		await tapMicrophone();
		await talk();
		swapLayouts(first);
		await settle();
		const menu = new MouseEvent("contextmenu", {
			bubbles: true,
			cancelable: true,
		});
		const opened = vi.fn();
		document.body.addEventListener("contextmenu", opened, { once: true });

		document.body.dispatchEvent(menu);

		expect(opened).toHaveBeenCalledOnce();
	});

	it("swallows the menu of the finger that held it", async () => {
		const first = openComposer();
		await holdMicrophone();
		await talk();
		swapLayouts(first);
		await settle();
		const opened = vi.fn();
		document.body.addEventListener("contextmenu", opened, { once: true });

		document.body.dispatchEvent(
			new MouseEvent("contextmenu", { bubbles: true, cancelable: true }),
		);

		expect(opened).not.toHaveBeenCalled();
		document.body.removeEventListener("contextmenu", opened);
	});

	it("starts with its fields already faded and its bar already there", async () => {
		const first = openComposer();
		await tapMicrophone();
		await talk();
		const played: { slot: string | null; ms: unknown }[] = [];
		Element.prototype.animate = function (keyframes, options) {
			if ((keyframes as Keyframe[]).length > 0)
				played.push({
					slot: this.getAttribute("data-slot"),
					ms: (options as KeyframeAnimationOptions).duration,
				});
			return new InstantAnimation() as unknown as Animation;
		};

		swapLayouts(first);
		await settle();

		const field = find('[data-slot="message-composer"] textarea').closest(
			".transition-opacity",
		)!;
		expect(field.classList).toContain("opacity-0");
		expect(
			played.filter(({ slot }) => slot === "voice-recording-bar"),
		).toEqual([{ slot: "voice-recording-bar", ms: 0 }]);
	});

	it("keeps the focus on the button that had it", async () => {
		const first = openComposer();
		await tapMicrophone();
		await talk();
		recorder().focus();

		swapLayouts(first);
		await settle();

		expect(document.activeElement).toBe(recorder());
		await pressWith({ target: recorder(), pointerId: 3 });
		await settle();
		expect(document.activeElement?.getAttribute("aria-label")).toBe(
			"Record voice message",
		);
	});

	it("keeps the focus on Cancel", async () => {
		const first = openComposer();
		await tapMicrophone();
		await talk();
		cancelButton().focus();

		swapLayouts(first);
		await settle();

		expect(document.activeElement).toBe(cancelButton());
	});

	it("grows its circle when it first shows after a swap while starting", async () => {
		const { resolve } = pendingStart();
		const first = openComposer();
		await tapMicrophone();
		swapLayouts(first);
		await settle();
		const played: Keyframe[][] = [];
		Element.prototype.animate = function (keyframes) {
			if (this.matches(RECORDER)) played.push(keyframes as Keyframe[]);
			return new InstantAnimation() as unknown as Animation;
		};

		resolve({ kind: "ready" });
		await settle();

		expect(played.filter(([first]) => first?.scale)).toHaveLength(1);
	});

	it("ignores the click of a finger that locked it and is still down", async () => {
		const first = openComposer();
		const thumb = await holdMicrophone();
		await talk();
		thumb.move({ dy: -LOCK_DRAG_PX });
		await settle();
		swapLayouts(first);
		await settle();
		const elsewhere = document.createElement("a");
		const followed = vi.fn();
		elsewhere.addEventListener("click", followed);
		document.body.append(elsewhere);

		fingerOn(document.body).up();
		tap(elsewhere);

		expect(followed).not.toHaveBeenCalled();
		elsewhere.remove();
	});

	it.each([
		["sent", () => pressWith({ target: recorder(), pointerId: 3 })],
		["canceled", () => pressWith({ target: cancelButton(), pointerId: 4 })],
	])("still fades its bar out when it is %s", async (_how, end) => {
		const first = openComposer();
		await tapMicrophone();
		await talk();
		swapLayouts(first);
		await settle();
		const lengths: unknown[] = [];
		Element.prototype.animate = function (keyframes, options) {
			if (this.matches(BAR) && (keyframes as Keyframe[]).length > 0)
				lengths.push((options as KeyframeAnimationOptions).duration);
			return { onfinish: null, cancel: () => {} } as unknown as Animation;
		};

		await end();

		expect(lengths).toEqual([150]);
	});

	it("never shows the fields it covers, not even for a frame", async () => {
		const first = openComposer();
		await tapMicrophone();
		await talk();
		const shownThenFaded: string[] = [];
		const watcher = new MutationObserver((records) => {
			for (const { target, oldValue } of records) {
				const now = (target as Element).classList;
				if (
					now.contains("transition-opacity") &&
					now.contains("opacity-0") &&
					!oldValue?.includes("opacity-0")
				)
					shownThenFaded.push(now.value);
			}
		});
		watcher.observe(document.body, {
			subtree: true,
			attributes: true,
			attributeFilter: ["class"],
			attributeOldValue: true,
		});

		swapLayouts(first);
		await settle();
		watcher.disconnect();

		expect(shownThenFaded).toEqual([]);
	});

	it("that is full stays full", async () => {
		const first = openComposer();
		await tapMicrophone();
		await talk();
		await emit({ type: "limit" });

		swapLayouts(first);
		await settle();

		expect(stopwatch()).toBe("1:05,0");
		expect(find('[data-slot="voice-recording-dot"]').classList).toContain(
			"bg-green-600",
		);
		expect(voice.cancelVoice).not.toHaveBeenCalled();
	});

	it("shows its circle at once instead of growing it again", async () => {
		const first = openComposer();
		await tapMicrophone();
		await talk();
		const played: Keyframe[][] = [];
		Element.prototype.animate = function (keyframes) {
			if (this.closest(RECORDER)) played.push(keyframes as Keyframe[]);
			return new InstantAnimation() as unknown as Animation;
		};

		swapLayouts(first);
		await settle();

		expect(shown(RECORDER)).toBe(true);
		expect(played).toEqual([]);
		expect(recorder().getAttribute("aria-label")).toBe(
			"Send voice message",
		);
	});

	it("lets the next recording in the new composer grow as usual", async () => {
		const first = openComposer();
		await tapMicrophone();
		await talk();
		swapLayouts(first);
		await settle();
		await pressWith({ target: cancelButton(), pointerId: 4 });
		await vi.advanceTimersByTimeAsync(1000);
		await settle();
		const played: Keyframe[][] = [];
		Element.prototype.animate = function (keyframes) {
			if (this.matches(RECORDER)) played.push(keyframes as Keyframe[]);
			return new InstantAnimation() as unknown as Animation;
		};

		await tapMicrophone();

		expect(played.filter(([first]) => first?.scale)).toHaveLength(1);
	});

	it("is discarded quietly when the new composer shows another conversation", async () => {
		const first = openComposer();
		await tapMicrophone();
		await talk();

		swapLayouts(first, { conversationId: "b:2" });
		await settle();

		expect(recordingShown()).toBe(false);
		expect(voice.cancelVoice).toHaveBeenCalledOnce();
		expect(toasts()).toEqual([]);
	});

	it("is interrupted when no composer takes it over", async () => {
		const first = openComposer();
		await tapMicrophone();
		await talk();

		first.unmount();
		await vi.advanceTimersByTimeAsync(ADOPTION_PATIENCE_MS);

		const second = openComposer();
		await settle();
		await expectInterrupted();
		void second;
	});
});

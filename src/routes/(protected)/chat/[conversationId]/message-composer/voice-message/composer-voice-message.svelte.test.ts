// @vitest-environment jsdom

import { cleanup } from "@testing-library/svelte";
import { describe, expect, it, onTestFinished, vi } from "vitest";

import {
	backGestureEventHandlers,
	runBackGestureHandlers,
} from "#lib/platform/back-gesture-event.svelte.ts";
import { registerModal } from "#lib/platform/modal-presence.svelte.ts";
import type { VoiceStart } from "#lib/platform/voice-recorder.ts";
import { haptics, sonner, voice } from "./composer-voice-mocks-test-helpers";
import {
	answerStartWith,
	attempt,
	BAR,
	cancelButton,
	emit,
	expectDiscarded,
	expectDiscardedQuietly,
	expectInterrupted,
	find,
	holdMicrophone,
	microphone,
	MICROPHONE,
	navigate,
	openComposer,
	pauseBetweenPresses,
	pendingStart,
	pressWith,
	RECORDER,
	recorder,
	recordingShown,
	REPLIED_TO,
	settle,
	shown,
	talk,
	tapMicrophone,
	toasts,
	useComposer,
} from "./composer-voice-test-helpers";
import { CANCEL_DRAG_PX, LOCK_DRAG_PX } from "./voice-drag";
import { click, fingerOn } from "./voice-gesture-test-helpers";
import { HOLD_MS } from "./voice-gesture.svelte";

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

function openMenu() {
	const closeMenu = () => false;
	backGestureEventHandlers.set(closeMenu, "overlay");
	onTestFinished(() => {
		backGestureEventHandlers.delete(closeMenu);
	});
}

function expectSent(onSend: unknown) {
	expect(onSend).toHaveBeenCalledExactlyOnceWith([
		expect.objectContaining({
			optimistic: expect.objectContaining({ type: "Audio" }),
		}),
	]);
}

describe("starting a voice message", () => {
	it("shows no recording UI before the microphone delivers", async () => {
		const { promise, resolve } = Promise.withResolvers<VoiceStart>();
		answerStartWith(promise);
		openComposer();

		await tapMicrophone();
		expect(voice.startVoice).toHaveBeenCalledOnce();
		expect(recordingShown()).toBe(false);

		resolve({ kind: "ready" });
		await settle();
		expect(shown(RECORDER)).toBe(true);
		expect(shown(BAR)).toBe(true);
	});

	it.each([
		["permissionGranted", 0],
		["permissionDeclined", 0],
		["permissionBlocked", 1],
		["noMicrophone", 1],
	] as const)(
		"shows no recording UI when refused with %s",
		async (reason, toasts) => {
			answerStartWith({ kind: "refused", reason });
			openComposer();

			await tapMicrophone();

			expect(recordingShown()).toBe(false);
			expect(sonner.toast.error).toHaveBeenCalledTimes(toasts);
			expect(voice.startVoice).toHaveBeenCalledOnce();
		},
	);

	it.each([
		["disabled", { disabled: true }],
		["leaving", { leaving: true }],
	])(
		"starts nothing when the composer is %s before the press becomes a hold",
		async (_name, changes) => {
			const { change } = openComposer();

			fingerOn(microphone()).down();
			await change(changes);
			await vi.advanceTimersByTimeAsync(HOLD_MS);

			expect(voice.startVoice).not.toHaveBeenCalled();
		},
	);

	it.each([
		["tap", async () => tapMicrophone()],
		[
			"hold",
			async () => {
				(await holdMicrophone()).up();
			},
		],
		["Back", () => Promise.resolve(runBackGestureHandlers())],
	])("gives up an unanswered start on a %s", async (_what, act) => {
		const { resolve } = pendingStart();
		openComposer();
		await tapMicrophone();

		await act();
		resolve({ kind: "ready" });

		await expectDiscardedQuietly();
		expect(voice.startVoice).toHaveBeenCalledOnce();
	});

	it("gives up an unanswered start on Escape in the field, keeping the reply", async () => {
		const { resolve } = pendingStart();
		const { textarea, onCancelReply } = openComposer({
			replyTo: REPLIED_TO,
		});
		await tapMicrophone();

		textarea.dispatchEvent(
			new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
		);
		resolve({ kind: "ready" });

		await expectDiscardedQuietly();
		expect(onCancelReply).not.toHaveBeenCalled();
	});

	it("gives up an unanswered start when text arrives, which can then be sent", async () => {
		const { resolve } = pendingStart();
		const { textarea } = openComposer();
		await tapMicrophone();

		textarea.value = "typed";
		textarea.dispatchEvent(new InputEvent("input", { bubbles: true }));
		await settle();
		resolve({ kind: "ready" });

		await expectDiscardedQuietly();
		expect(textarea.value).toBe("typed");
		expect(shown('[aria-label="Send message"]')).toBe(true);
		expect(shown(MICROPHONE)).toBe(false);
	});

	it("gives up an unanswered start quietly when a modal opens", async () => {
		const { resolve } = pendingStart();
		openComposer();
		await tapMicrophone();

		onTestFinished(registerModal());
		await settle();
		resolve({ kind: "ready" });

		await expectDiscardedQuietly();
	});

	it("starts nothing under a modal", async () => {
		const close = registerModal();
		openComposer();

		await tapMicrophone();
		(await holdMicrophone()).up();
		expect(voice.startVoice).not.toHaveBeenCalled();

		close();
		await tapMicrophone();
		expect(shown(RECORDER)).toBe(true);
	});

	it("starts behind a menu that only dismisses itself", async () => {
		const { resolve } = pendingStart();
		openComposer();
		await tapMicrophone();

		openMenu();
		await settle();
		resolve({ kind: "ready" });
		await settle();

		expect(shown(RECORDER)).toBe(true);
	});

	it.each([
		["sending", () => pressWith({ target: recorder(), pointerId: 3 })],
		["a native end", () => emit({ type: "ended", reason: "deviceLost" })],
	])("ignores a tap that lands right after %s", async (_what, end) => {
		openComposer();
		await tapMicrophone();
		await talk();

		await end();
		await tapMicrophone();
		expect(voice.startVoice).toHaveBeenCalledOnce();

		await pauseBetweenPresses();
		await tapMicrophone();
		expect(voice.startVoice).toHaveBeenCalledTimes(2);
	});

	it("offers Cancel after a tap and the slide hint while held", async () => {
		openComposer();

		await holdMicrophone();
		expect(find(BAR).textContent).toContain("Slide to cancel");
		expect(shown(`${BAR} button`)).toBe(false);
		cleanup();

		openComposer();
		await tapMicrophone();
		expect(cancelButton().textContent).toContain("Cancel");
		expect(find(BAR).textContent).not.toContain("Slide to cancel");
	});

	it("counts up from 0:00,0", async () => {
		openComposer();

		await tapMicrophone();
		expect(find("[role=timer]").textContent.trim()).toBe("0:00,0");

		await vi.advanceTimersByTimeAsync(1260);
		expect(find("[role=timer]").textContent.trim()).toBe("0:01,2");
	});
});

describe("sending a voice message", () => {
	it("sends what was held when the finger lifts", async () => {
		const { onSend } = openComposer();

		const finger = await holdMicrophone();
		await talk();
		finger.up();
		await settle();

		expectSent(onSend);
		expect(recordingShown()).toBe(false);
	});

	it("sends a locked recording with a tap on the circle", async () => {
		const { onSend } = openComposer();

		await tapMicrophone();
		await talk();
		await pressWith({ target: recorder(), pointerId: 3 });

		expectSent(onSend);
		expect(recordingShown()).toBe(false);
	});

	it("discards what is too short to be a message", async () => {
		const { onSend } = openComposer();

		await tapMicrophone();
		await pressWith({ target: recorder(), pointerId: 3 });

		await expectDiscardedQuietly();
		expect(onSend).not.toHaveBeenCalled();
	});

	it("sends with a second finger while the one that locked it is still down", async () => {
		const { onSend } = openComposer();

		const thumb = await holdMicrophone();
		thumb.move({ dy: -LOCK_DRAG_PX });
		await talk();
		await pressWith({ target: recorder(), pointerId: 2 });

		expectSent(onSend);
	});

	it("gives the finger that locked it nothing more to do", async () => {
		const { onSend } = openComposer();

		const thumb = await holdMicrophone();
		thumb.move({ dy: -LOCK_DRAG_PX });
		await talk();
		thumb.move({ dx: -CANCEL_DRAG_PX });
		fingerOn(recorder()).up();
		click(recorder(), { detail: 1, pointerType: "touch" });
		await settle();

		expect(onSend).not.toHaveBeenCalled();
		expect(voice.cancelVoice).not.toHaveBeenCalled();
		expect(shown(RECORDER)).toBe(true);
	});

	it("offers the circle to nobody while the microphone is held", async () => {
		openComposer();

		const thumb = await holdMicrophone();
		expect(recorder().getAttribute("aria-hidden")).toBe("true");
		expect(recorder().tabIndex).toBe(-1);

		thumb.move({ dy: -LOCK_DRAG_PX });
		await settle();
		expect(recorder().getAttribute("aria-hidden")).toBeNull();
		expect(recorder().getAttribute("aria-label")).toBe(
			"Send voice message",
		);
		expect(recorder().tabIndex).toBe(0);
	});
});

describe("discarding a voice message", () => {
	it("discards with the Cancel button", async () => {
		const { onSend } = openComposer();

		await tapMicrophone();
		await pressWith({ target: cancelButton(), pointerId: 4 });

		await expectDiscarded();
		expect(onSend).not.toHaveBeenCalled();
	});

	it("discards when the finger slides to the cancel distance", async () => {
		const { onSend } = openComposer();

		const thumb = await holdMicrophone();
		thumb.move({ dx: -CANCEL_DRAG_PX });

		await expectDiscarded();
		thumb.up();
		await settle();
		expect(onSend).not.toHaveBeenCalled();
	});

	it.each([
		[
			"the Cancel button",
			() => pressWith({ target: cancelButton(), pointerId: 4 }),
		],
		["Back", runBackGestureHandlers],
		[
			"Escape in the field",
			() =>
				find("textarea").dispatchEvent(
					new KeyboardEvent("keydown", {
						key: "Escape",
						bubbles: true,
					}),
				),
		],
		["a slide", () => fingerOn(microphone()).move({ dx: -CANCEL_DRAG_PX })],
	])("is felt like the start when it is %s", async (how, discard) => {
		openComposer();
		if (how === "a slide") await holdMicrophone();
		else await tapMicrophone();

		await Promise.resolve(discard());

		await expectDiscarded();
		expect(haptics.playHaptic.mock.calls).toEqual([["tap"], ["tap"]]);
	});

	const LEAVING = [
		["the conversation changes", { conversationId: "b:2" }],
		[
			"another conversation starts loading",
			{ conversationId: "b:2", disabled: true },
		],
		["the screen starts leaving", { leaving: true }],
		[
			"the screen starts leaving a lost conversation",
			{ leaving: true, disabled: true },
		],
	] as const;

	it.each(LEAVING)("discards quietly when %s", async (_when, changes) => {
		const { change } = openComposer();

		await tapMicrophone();
		await change(changes);

		await expectDiscardedQuietly();
		expect(haptics.playHaptic).toHaveBeenCalledOnce();
	});

	it.each(LEAVING)(
		"drops an unanswered start quietly when %s",
		async (_when, changes) => {
			const { resolve } = pendingStart();
			const { change } = openComposer();

			await tapMicrophone();
			await change(changes);
			resolve({ kind: "ready" });

			await expectDiscardedQuietly();
		},
	);

	it("explains that a conversation that became unavailable ended it", async () => {
		const { change } = openComposer();

		await tapMicrophone();
		await change({ disabled: true });

		await expectInterrupted();
	});

	it("drops an unanswered start quietly when the conversation becomes unavailable", async () => {
		const { resolve } = pendingStart();
		const { change } = openComposer();

		await tapMicrophone();
		await change({ disabled: true });
		resolve({ kind: "ready" });

		await expectDiscardedQuietly();
	});

	it.each([
		["locked", tapMicrophone],
		["held", holdMicrophone],
	])("explains that a modal ended a %s recording", async (_mode, record) => {
		openComposer();

		await record();
		onTestFinished(registerModal());

		await expectInterrupted();
	});

	it("explains that the system took the touch away", async () => {
		openComposer();

		const thumb = await holdMicrophone();
		thumb.cancel();

		await expectInterrupted();
	});

	it("records on behind a menu that only dismisses itself", async () => {
		openComposer();
		await tapMicrophone();

		openMenu();
		await settle();

		expect(shown(RECORDER)).toBe(true);
		expect(voice.cancelVoice).not.toHaveBeenCalled();
	});

	it("goes on when an unrelated property of the composer changes", async () => {
		const { change } = openComposer();

		await tapMicrophone();
		await change({ onSend: () => {} });
		await settle();

		expect(shown(RECORDER)).toBe(true);
		expect(voice.cancelVoice).not.toHaveBeenCalled();
	});

	it("explains that a layout change took the composer away", async () => {
		const { unmount } = openComposer();

		await tapMicrophone();
		unmount();

		await expectInterrupted();
	});

	it("drops an unanswered start quietly when the composer goes away", async () => {
		const { resolve } = pendingStart();
		const { unmount } = openComposer();

		await tapMicrophone();
		unmount();
		resolve({ kind: "ready" });

		await expectDiscardedQuietly();
	});

	it.each([
		[
			"a navigation",
			() => {
				navigate({ to: "/chat" });
				return settle();
			},
		],
		["Cancel", () => pressWith({ target: cancelButton(), pointerId: 4 })],
	])(
		"says nothing about a recording gone by %s before the composer went away",
		async (_what, leave) => {
			const { unmount } = openComposer();

			await tapMicrophone();
			await leave();
			unmount();

			await expectDiscardedQuietly();
		},
	);

	it("leaves a message that is being sent alone when the next press slides away", async () => {
		const finish = Promise.withResolvers<{ durationMs: number }>();
		voice.finishVoice.mockReturnValueOnce(finish.promise);
		const { onSend } = openComposer();

		await tapMicrophone();
		await talk();
		await pressWith({ target: recorder(), pointerId: 3 });
		const sent = attempt();
		await pauseBetweenPresses();
		const thumb = await holdMicrophone();
		thumb.move({ dx: -CANCEL_DRAG_PX });
		thumb.up();
		finish.resolve({ durationMs: 4000 });
		await settle();

		expect(attempt()).not.toBe(sent);
		expect(voice.cancelVoice.mock.calls).toEqual([[attempt()]]);
		expect(onSend).toHaveBeenCalledOnce();
	});

	it("leaves a message that is being sent alone when the composer goes away", async () => {
		const finish = Promise.withResolvers<{ durationMs: number }>();
		voice.finishVoice.mockReturnValueOnce(finish.promise);
		const { onSend, unmount } = openComposer();

		await tapMicrophone();
		await talk();
		await pressWith({ target: recorder(), pointerId: 3 });
		unmount();
		finish.resolve({ durationMs: 4000 });
		await settle();

		expectSent(onSend);
		expect(voice.cancelVoice).not.toHaveBeenCalled();
		expect(toasts()).toEqual([]);
	});

	it("is gone by the time a navigation copies the screen", async () => {
		openComposer();

		await tapMicrophone();
		navigate({ to: "/chat" });

		expect(shown(RECORDER)).toBe(false);
		await expectDiscarded();
	});

	it.each([
		["another page", { to: "/chat" }],
		["another conversation", { to: "/chat/b:2" }],
		[
			"another app",
			{ to: "https://example.com/chat/a:1", willUnload: true },
		],
		["nowhere, as a reload does", { to: null, willUnload: true }],
	])("discards quietly when the page goes to %s", async (_where, leaving) => {
		openComposer();

		await tapMicrophone();
		navigate(leaving);

		await expectDiscardedQuietly();
		expect(haptics.playHaptic).toHaveBeenCalledOnce();
	});

	it.each([
		["the same address", { to: "/chat/a:1" }],
		["another query of it", { to: "/chat/a:1?locale=ar" }],
		["another part of it", { to: "/chat/a:1#newest" }],
	])("goes on when the page goes to %s", async (_where, leaving) => {
		const { onSend } = openComposer();

		await tapMicrophone();
		navigate(leaving);
		await talk();

		expect(shown(RECORDER)).toBe(true);
		expect(voice.cancelVoice).not.toHaveBeenCalled();
		await pressWith({ target: recorder(), pointerId: 3 });
		expectSent(onSend);
	});

	it("keeps starting when the page goes to the same address", async () => {
		const { resolve } = pendingStart();
		openComposer();

		await tapMicrophone();
		navigate({ to: "/chat/a:1" });
		resolve({ kind: "ready" });
		await settle();

		expect(shown(RECORDER)).toBe(true);
	});

	it("leaves a message that is being sent alone when the page navigates", async () => {
		const finish = Promise.withResolvers<{ durationMs: number }>();
		voice.finishVoice.mockReturnValueOnce(finish.promise);
		const { onSend } = openComposer();

		await tapMicrophone();
		await talk();
		await pressWith({ target: recorder(), pointerId: 3 });
		navigate({ to: "/chat" });
		finish.resolve({ durationMs: 4000 });
		await settle();

		expect(voice.cancelVoice).not.toHaveBeenCalled();
		expect(onSend).toHaveBeenCalledOnce();
	});

	it("discards with Back before anything below it reacts", async () => {
		const onCancelReply = vi.fn();
		openComposer({ replyTo: REPLIED_TO, onCancelReply });

		await tapMicrophone();
		expect(runBackGestureHandlers()).toBe(true);

		await expectDiscarded();
		expect(onCancelReply).not.toHaveBeenCalled();
	});

	it("discards with Back before a reply armed during the recording", async () => {
		const { change, onCancelReply } = openComposer();

		await tapMicrophone();
		await change({ replyTo: REPLIED_TO });
		runBackGestureHandlers();
		await expectDiscarded();
		expect(onCancelReply).not.toHaveBeenCalled();

		runBackGestureHandlers();
		expect(onCancelReply).toHaveBeenCalledOnce();
	});

	it("goes away when the recorder ends it", async () => {
		openComposer();

		await tapMicrophone();
		await emit({ type: "ended", reason: "deviceLost" });

		expect(recordingShown()).toBe(false);
		expect(sonner.toast.error).toHaveBeenCalledOnce();
	});
});

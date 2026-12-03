// @vitest-environment jsdom

import { afterEach, describe, expect, it, vi } from "vitest";

import { runBackGestureHandlers } from "#lib/platform/back-gesture-event.svelte.ts";
import { touchHeld } from "#lib/platform/held-touch.ts";
import { registerModal } from "#lib/platform/modal-presence.svelte.ts";
import { makeStack } from "#lib/platform/system-back-gesture-test-helpers.svelte.ts";
import { attachSystemBackGesture } from "#lib/platform/system-back-gesture.svelte.ts";
import type { VoiceStart } from "#lib/platform/voice-recorder.ts";
import {
	composerSheets,
	conversations,
	exclusion,
	voice,
} from "./composer-voice-mocks-test-helpers";
import {
	answerStartWith,
	BAR,
	cancelButton,
	emit,
	expectDiscarded,
	find,
	holdMicrophone,
	MICROPHONE,
	microphone,
	openComposer,
	outOfReach,
	pauseBetweenPresses,
	pendingStart,
	pressWith,
	RECORDER,
	recorder,
	recordingShown,
	REPLIED_TO,
	settle,
	shown,
	showSoftKeyboard,
	talk,
	tapMicrophone,
	useComposer,
} from "./composer-voice-test-helpers";
import { LOCK_DRAG_PX } from "./voice-drag";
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

function descriptionOf(element: HTMLElement): string | undefined {
	const id = element.getAttribute("aria-describedby");
	return id === null
		? undefined
		: document.getElementById(id)?.textContent.trim();
}

describe("the composer behind a recording", () => {
	it("takes no text, leaving the draft as it was", async () => {
		const { textarea } = openComposer();
		await tapMicrophone();
		const typing = new InputEvent("beforeinput", {
			bubbles: true,
			cancelable: true,
			data: "a",
		});

		textarea.dispatchEvent(typing);
		textarea.value = "composed by a soft keyboard";
		textarea.dispatchEvent(new InputEvent("input", { bubbles: true }));
		await settle();

		expect(typing.defaultPrevented).toBe(true);
		expect(textarea.value).toBe("");
		expect(conversations.drafts?.get("a:1")).toBe("");
		expect(shown(RECORDER)).toBe(true);
	});

	it("takes text again after the recording", async () => {
		const { textarea } = openComposer();
		await tapMicrophone();
		await pressWith({ target: cancelButton(), pointerId: 4 });

		textarea.value = "typed";
		textarea.dispatchEvent(new InputEvent("input", { bubbles: true }));
		await settle();

		expect(textarea.value).toBe("typed");
	});

	it("offers it as closed to media until it is over", async () => {
		openComposer();
		const composer = () => composerSheets.current?.composer?.context();
		expect(composer()?.recording).toBe(false);

		await tapMicrophone();
		expect(composer()?.recording).toBe(true);

		await pressWith({ target: cancelButton(), pointerId: 4 });
		expect(composer()?.recording).toBe(false);
	});

	it("keeps the caret in a focused field, so its keyboard stays up", async () => {
		const { textarea } = openComposer();
		textarea.focus();

		await tapMicrophone();
		const press = new MouseEvent("mousedown", {
			bubbles: true,
			cancelable: true,
		});
		find(BAR).dispatchEvent(press);

		expect(press.defaultPrevented).toBe(true);
		expect(document.activeElement).toBe(textarea);
		expect(outOfReach(textarea)).toBe(false);
		expect(textarea.tabIndex).toBe(-1);
	});

	it.each([
		["circle", RECORDER],
		["bar", BAR],
		["microphone", MICROPHONE],
	])(
		"lets a press on the %s take focus off the field only when its keyboard is down",
		async (_name, selector) => {
			openComposer();
			await tapMicrophone();
			const holdsFocus = (type: string) => {
				const press = new MouseEvent(type, {
					bubbles: true,
					cancelable: true,
					button: 2,
				});
				find(selector).dispatchEvent(press);
				return press.defaultPrevented;
			};

			for (const keyboard of [true, false, true]) {
				showSoftKeyboard(keyboard);
				expect(holdsFocus("pointerdown")).toBe(keyboard);
				expect(holdsFocus("mousedown")).toBe(keyboard);
			}
		},
	);

	it("tells a screen reader on the focused field that it is recording", async () => {
		const { textarea } = openComposer();
		textarea.focus();

		await tapMicrophone();
		expect(textarea.closest("[aria-hidden=true]")).toBeNull();
		expect(textarea.getAttribute("aria-disabled")).toBe("true");
		expect(descriptionOf(textarea)).toBe("Recording voice message");

		await pressWith({ target: cancelButton(), pointerId: 4 });
		expect(textarea.getAttribute("aria-disabled")).toBeNull();
		expect(textarea.getAttribute("aria-describedby")).toBeNull();
	});

	it("announces the recording and its end in a status that was there before it", async () => {
		openComposer();
		const status = find('[role="status"]');
		expect(status.textContent.trim()).toBe("");

		await tapMicrophone();
		expect(status.textContent.trim()).toBe("Recording voice message");

		await pressWith({ target: cancelButton(), pointerId: 4 });
		expect(status.textContent.trim()).toBe("Recording stopped");
		expect(find('[role="status"]')).toBe(status);
	});

	it("keeps focus on the circle when a message to reply to is picked", async () => {
		const { change } = openComposer();
		microphone().focus();
		await tapMicrophone();
		expect(document.activeElement).toBe(recorder());

		await change({ replyTo: REPLIED_TO });

		expect(document.activeElement).toBe(recorder());
	});

	it("cancels the recording, not the reply, on Escape in the field", async () => {
		const { textarea, onCancelReply } = openComposer({
			replyTo: REPLIED_TO,
		});
		await tapMicrophone();

		textarea.dispatchEvent(
			new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
		);

		await expectDiscarded();
		expect(onCancelReply).not.toHaveBeenCalled();
	});

	it.each(["GIFs and stickers", "Add attachment"])(
		"puts the %s button out of reach until it is over",
		async (name) => {
			openComposer({ replyTo: REPLIED_TO });
			const button = find(`[aria-label="${name}"]`);

			await tapMicrophone();
			expect(outOfReach(button)).toBe(true);

			await pressWith({ target: cancelButton(), pointerId: 4 });
			expect(outOfReach(button)).toBe(false);
		},
	);

	it("takes no focus for a reply armed while the microphone opens", async () => {
		const { resolve } = pendingStart();
		const { change, textarea } = openComposer();
		await tapMicrophone();

		await change({ replyTo: REPLIED_TO });
		expect(document.activeElement).not.toBe(textarea);

		resolve({ kind: "ready" });
		await settle();
		expect(document.activeElement).not.toBe(textarea);
		expect(shown(RECORDER)).toBe(true);
	});

	it("shows what it will quote, which can be taken back meanwhile", async () => {
		const { change, onCancelReply } = openComposer();
		await tapMicrophone();

		await change({ replyTo: REPLIED_TO });

		const cancelReply = find('[aria-label="Cancel reply"]');
		expect(outOfReach(cancelReply)).toBe(false);
		expect(cancelReply.closest(".opacity-0")).toBeNull();
		expect(document.body.textContent).toContain("the quoted text");
		cancelReply.click();
		expect(onCancelReply).toHaveBeenCalledOnce();
		expect(shown(RECORDER)).toBe(true);
	});
});

describe("a back swipe", () => {
	let detach = () => {};

	afterEach(() => {
		detach();
		detach = () => {};
	});

	function swipedStack() {
		const { stack, slide } = makeStack();
		detach = attachSystemBackGesture(stack);
		return { stack, slide };
	}

	it("cannot begin under a locked recording", async () => {
		openComposer();
		expect(touchHeld()).toBe(false);

		await tapMicrophone();
		expect(touchHeld()).toBe(true);

		await pressWith({ target: cancelButton(), pointerId: 4 });
		expect(touchHeld()).toBe(false);
	});

	it.each([
		["a tap", async () => tapMicrophone()],
		[
			"a hold that was locked",
			async () => {
				const thumb = await holdMicrophone();
				thumb.move({ dy: -LOCK_DRAG_PX });
				thumb.up({ dy: -LOCK_DRAG_PX });
				await settle();
			},
		],
	])(
		"cannot begin while the microphone opens after %s",
		async (_how, start) => {
			const { promise, resolve } = Promise.withResolvers<VoiceStart>();
			answerStartWith(promise);
			openComposer();

			await start();
			expect(voice.startVoice).toHaveBeenCalledOnce();
			expect(recordingShown()).toBe(false);
			expect(touchHeld()).toBe(true);

			resolve({ kind: "refused", reason: "noMicrophone" });
			await settle();
			expect(touchHeld()).toBe(false);
		},
	);

	it("can begin again while a sent message still plays its exit", async () => {
		openComposer();
		await tapMicrophone();
		await talk();
		Element.prototype.animate = () =>
			({ onfinish: null, cancel: () => {} }) as unknown as Animation;

		await pressWith({ target: recorder(), pointerId: 3 });

		expect(shown(RECORDER)).toBe(true);
		expect(touchHeld()).toBe(false);
	});

	it.each([
		["is tracked", () => swipedStack().stack.beginSwipeBack()],
		["slides the screen", () => swipedStack().slide(true)],
	])("that %s lets no press start a recording", async (_what, swipe) => {
		openComposer();
		swipe();

		await tapMicrophone();
		(await holdMicrophone()).up();

		expect(voice.startVoice).not.toHaveBeenCalled();
	});

	it("that began under a press lets it become no hold", async () => {
		openComposer();
		const { stack } = swipedStack();

		fingerOn(microphone()).down();
		stack.beginSwipeBack();
		await vi.advanceTimersByTimeAsync(HOLD_MS);

		expect(voice.startVoice).not.toHaveBeenCalled();
	});

	it("that is over lets the next press start a recording", async () => {
		openComposer();
		const { stack } = swipedStack();
		stack.beginSwipeBack();
		stack.cancelSwipeBack();

		await tapMicrophone();

		expect(shown(RECORDER)).toBe(true);
	});

	it("can begin again when the composer goes away", async () => {
		const { unmount } = openComposer();
		await tapMicrophone();

		unmount();

		expect(touchHeld()).toBe(false);
	});
});

describe("the edge gesture beside the microphone", () => {
	it("is kept off the microphone while it is offered or recording", async () => {
		const { textarea } = openComposer();
		expect(exclusion.element).toBe(microphone());

		await tapMicrophone();
		expect(exclusion.element).toBe(microphone());

		await pressWith({ target: cancelButton(), pointerId: 4 });
		textarea.value = "typed";
		textarea.dispatchEvent(new InputEvent("input", { bubbles: true }));
		await settle();
		expect(exclusion.element).toBeNull();
	});

	it.each([
		["the composer is disabled", { disabled: true }],
		["the screen is leaving", { leaving: true }],
	])("is given back while %s", async (_when, changes) => {
		const { change } = openComposer();

		await change(changes);

		expect(exclusion.element).toBeNull();
	});

	it("is given back while a modal covers the microphone", async () => {
		openComposer();

		const close = registerModal();
		await settle();
		expect(exclusion.element).toBeNull();

		close();
		await settle();
		expect(exclusion.element).toBe(microphone());
	});

	it("is given back when the composer goes away", () => {
		const { unmount } = openComposer();

		unmount();

		expect(exclusion.element).toBeNull();
	});
});

describe("recording with the keyboard", () => {
	async function startWithKeyboard() {
		microphone().focus();
		click(microphone(), { detail: 0 });
		await settle();
	}

	it("moves focus to the circle, which then sends", async () => {
		const { onSend } = openComposer();

		await startWithKeyboard();
		expect(document.activeElement).toBe(recorder());

		await talk();
		click(recorder(), { detail: 0 });
		await settle();
		expect(onSend).toHaveBeenCalledOnce();
	});

	it("takes the microphone out of the tab order until the recording ends", async () => {
		openComposer();

		await startWithKeyboard();
		expect(microphone().tabIndex).toBe(-1);
		expect(microphone().getAttribute("aria-hidden")).toBe("true");

		await talk();
		click(recorder(), { detail: 0 });
		await settle();
		expect(microphone().tabIndex).toBe(0);
		expect(microphone().getAttribute("aria-hidden")).toBeNull();
	});

	it("moves focus to the circle for a screen reader that never focused the microphone", async () => {
		openComposer();

		click(microphone(), { detail: 1, pointerType: "" });
		await settle();

		expect(document.activeElement).toBe(recorder());
	});

	it("hands focus back to the microphone when the recording ends", async () => {
		openComposer();

		await startWithKeyboard();
		await talk();
		click(recorder(), { detail: 0 });
		await settle();

		expect(document.activeElement).toBe(microphone());
	});

	it("hands focus back to the microphone from Cancel", async () => {
		openComposer();

		await startWithKeyboard();
		cancelButton().focus();
		click(cancelButton(), { detail: 0 });
		await settle();

		expect(document.activeElement).toBe(microphone());
	});

	it("hands focus back to the microphone when Back discards the recording", async () => {
		openComposer();

		await startWithKeyboard();
		runBackGestureHandlers();
		await settle();

		expect(recordingShown()).toBe(false);
		expect(document.activeElement).toBe(microphone());
	});

	it("leaves focus where it was moved before the recording ended", async () => {
		const { textarea } = openComposer();

		await startWithKeyboard();
		textarea.focus();
		runBackGestureHandlers();
		await settle();

		expect(document.activeElement).toBe(textarea);
	});

	it("leaves focus in the field when it was never on the recorder", async () => {
		const { textarea } = openComposer();
		textarea.focus();

		await tapMicrophone();
		await pressWith({ target: cancelButton(), pointerId: 4 });

		expect(document.activeElement).toBe(textarea);
	});

	it("starts another recording that a finger left over from the last one cannot end", async () => {
		openComposer();
		const thumb = await holdMicrophone();
		await emit({ type: "ended", reason: "interrupted" });

		await pauseBetweenPresses();
		await startWithKeyboard();
		thumb.up();
		await settle();

		expect(voice.startVoice).toHaveBeenCalledTimes(2);
		expect(shown(RECORDER)).toBe(true);
	});

	it.each([
		["microphone", MICROPHONE],
		["circle", RECORDER],
	])(
		"takes the first press of a key on the %s, not its repeats",
		async (_name, selector) => {
			openComposer();
			await tapMicrophone();
			const [first, repeated] = [false, true].map((repeat) => {
				const press = new KeyboardEvent("keydown", {
					key: "Enter",
					repeat,
					bubbles: true,
					cancelable: true,
				});
				find(selector).dispatchEvent(press);
				return press.defaultPrevented;
			});

			expect(first).toBe(false);
			expect(repeated).toBe(true);
		},
	);
});

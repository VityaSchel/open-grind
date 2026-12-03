import { cleanup, render } from "@testing-library/svelte";
import { flushSync } from "svelte";
import { afterEach, beforeEach, expect, vi } from "vitest";

import { Drafts } from "#lib/chat/drafts.svelte.ts";
import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import type { MessageDraft } from "#lib/model/messaging/messages.ts";
import type { VoiceEvent, VoiceStart } from "#lib/platform/voice-recorder.ts";
import { ComposerSheetsState } from "../composer-sheets-state.svelte";
import MessageComposer from "../MessageComposer.svelte";
import {
	composerSheets,
	conversations,
	haptics,
	navigations,
	sonner,
	voice,
} from "./composer-voice-mocks-test-helpers";
import { fingerOn } from "./voice-gesture-test-helpers";
import { HOLD_MS } from "./voice-gesture.svelte";
import { MIN_VOICE_MS, PRESS_PAUSE_MS } from "./voice-recording.svelte";

const FRAME_MS = 17;

export class InstantAnimation {
	onfinish: (() => void) | null = null;
	constructor() {
		queueMicrotask(() => this.onfinish?.());
	}
	cancel() {}
}

type Options = {
	conversationId?: string;
	disabled?: boolean;
	leaving?: boolean;
	replyTo?: unknown;
	onSend?: (drafts: MessageDraft[]) => void;
	onCancelReply?: () => void;
};

export function useComposer(): void {
	beforeEach(() => {
		vi.useFakeTimers();
		vi.stubGlobal(
			"ResizeObserver",
			class {
				observe() {}
				unobserve() {}
				disconnect() {}
			},
		);
		Element.prototype.animate = () =>
			new InstantAnimation() as unknown as Animation;
		Element.prototype.setPointerCapture = () => {};
		runningOn("windows");
		navigations.length = 0;
		conversations.drafts = new Drafts();
		composerSheets.current = new ComposerSheetsState();
		for (const command of Object.values(voice)) command.mockClear();
		sonner.toast.error.mockClear();
		haptics.playHaptic.mockClear();
		answerStartWith({ kind: "ready" });
	});

	afterEach(() => {
		cleanup();
		resetPlatform();
		delete window.__AndroidInsets;
		vi.unstubAllGlobals();
		vi.useRealTimers();
	});
}

export function answerStartWith(answer: VoiceStart | Promise<VoiceStart>) {
	voice.startVoice.mockImplementation(async () => answer);
}

export async function settle() {
	await vi.advanceTimersByTimeAsync(FRAME_MS);
	flushSync();
}

export async function talk() {
	await vi.advanceTimersByTimeAsync(MIN_VOICE_MS);
	await settle();
}

export async function pauseBetweenPresses() {
	await vi.advanceTimersByTimeAsync(PRESS_PAUSE_MS);
	await settle();
}

export function find(selector: string): HTMLElement {
	const found = document.querySelector<HTMLElement>(selector);
	if (found === null) throw new Error(`${selector} is not shown`);
	return found;
}

export function outOfReach(element: HTMLElement): boolean {
	const { parentElement } = element;
	if (element.inert) return true;
	return parentElement !== null && outOfReach(parentElement);
}

export const shown = (selector: string) =>
	document.querySelector(selector) !== null;

export const MICROPHONE = '[aria-label="Record voice message"]';
export const RECORDER = '[data-slot="voice-recorder"]';
export const BAR = '[data-slot="voice-recording-bar"]';

export const microphone = () => find(MICROPHONE);
export const recorder = () => find(RECORDER);
export const cancelButton = () => find(`${BAR} button`);
export const recordingShown = () => shown(RECORDER) || shown(BAR);

export function openComposer(options: Options = {}) {
	const props = {
		conversationId: "a:1",
		onSend: vi.fn<(sent: MessageDraft[]) => void>(),
		disabled: false,
		replyTo: null,
		onCancelReply: vi.fn(),
		...options,
	};
	const result = render(MessageComposer, { props: props as never });
	return {
		...props,
		change: async (changes: Options) => {
			const changed = result.rerender(changes as never);
			await settle();
			await changed;
		},
		unmount: result.unmount,
		textarea: result.container.querySelector("textarea")!,
	};
}

export async function tapMicrophone() {
	const finger = fingerOn(microphone());
	finger.down();
	finger.up();
	await settle();
}

export async function holdMicrophone() {
	const finger = fingerOn(microphone());
	finger.down();
	await vi.advanceTimersByTimeAsync(HOLD_MS);
	await settle();
	return finger;
}

export async function pressWith({
	target,
	pointerId,
}: {
	target: EventTarget;
	pointerId: number;
}) {
	const finger = fingerOn(target, { pointerId });
	finger.down();
	finger.up();
	await settle();
}

export function navigate({
	to,
	willUnload = false,
}: {
	to: string | null;
	willUnload?: boolean;
}) {
	const at = (path: string) => ({ url: new URL(path, "https://app.test") });
	for (const beforeNavigate of navigations)
		beforeNavigate({
			from: at("/chat/a:1"),
			to: to === null ? null : at(to),
			willUnload,
		});
}

export function showSoftKeyboard(shown: boolean) {
	runningOn("android");
	window.__AndroidInsets = {
		top: () => 0,
		bottom: () => 0,
		left: () => 0,
		right: () => 0,
		imeVisible: () => shown,
	};
}

export const attempt = () => voice.startVoice.mock.lastCall![0].attempt;

export async function emit(event: VoiceEvent) {
	voice.startVoice.mock.lastCall![0].onEvent(event);
	await settle();
}

const INTERRUPTED = "Recording was interrupted";

export const toasts = () =>
	sonner.toast.error.mock.calls.map(([message]) => message as string);

export async function expectInterrupted() {
	await expectDiscarded();
	expect(toasts()).toEqual([INTERRUPTED]);
}

export async function expectDiscardedQuietly() {
	await expectDiscarded();
	expect(toasts()).toEqual([]);
}

export async function expectDiscarded() {
	await settle();
	expect(recordingShown()).toBe(false);
	expect(voice.cancelVoice).toHaveBeenCalledWith(attempt());
	expect(voice.finishVoice).not.toHaveBeenCalled();
}

export const REPLIED_TO = {
	type: "Text",
	body: { text: "the quoted text" },
	messageId: "msg-quoted",
	conversationId: "a:1",
	senderId: 7,
	timestamp: 1_710_000_000_000,
	unsent: false,
	reactions: [],
};

export function pendingStart() {
	const start = Promise.withResolvers<VoiceStart>();
	answerStartWith(start.promise);
	return start;
}

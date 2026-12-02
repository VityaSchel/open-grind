import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { flushSync } from "svelte";
import { afterEach, beforeEach, vi } from "vitest";

import {
	type ApiResponseMessage,
	apiResponseMessageSchema,
} from "#lib/model/messaging/messages.ts";
import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import { pointerEvent } from "#lib/test/pointer.ts";
import Message from "../Message.svelte";
import type { LoadedVoice } from "./voice-loading";
import {
	audio,
	direction,
	frames,
	loadVoice,
	player,
	recording,
} from "./voice-message-mocks-test-helpers.svelte";

export const KEY = "900001";
export const LIST_URL =
	"https://cdns.grindr.com/audio/chat/voice.aac?Expires=1700000900&Signature=OLD";
export const RENEWED_URL =
	"https://cdns.grindr.com/audio/chat/voice.aac?Expires=1700009900&Signature=NEW";
export const BAR_COUNT = 24;
export const LOADED: LoadedVoice = {
	src: "blob:voice-900001",
	levels: Array.from({ length: 96 }, (_, level) => level / 95),
	durationMs: 21_000,
};
export const VOICE = '[data-slot="voice-message"]';
export const PLAY = { name: "Play voice message" };
export const PAUSE = { name: "Pause voice message" };
export const DIM = "bg-black/30";
export const capture = vi.fn();

const VOICE_BODY = {
	mediaId: 900_001,
	mediaHash: "a".repeat(64),
	url: LIST_URL,
	contentType: "audio/aac",
	length: 21_000,
	expiresAt: null,
};
const WAVEFORM_LEFT = 100;
const WAVEFORM_WIDTH = 120;

class FakeIntersectionObserver {
	static watching = new Set<FakeIntersectionObserver>();
	readonly #callback: IntersectionObserverCallback;
	readonly #nodes = new Set<Element>();
	readonly options: IntersectionObserverInit | undefined;

	constructor(
		callback: IntersectionObserverCallback,
		options?: IntersectionObserverInit,
	) {
		this.#callback = callback;
		this.options = options;
	}

	watches(node: Element): boolean {
		return this.#nodes.has(node);
	}

	observe(node: Element) {
		this.#nodes.add(node);
		FakeIntersectionObserver.watching.add(this);
	}

	unobserve(node: Element) {
		this.#nodes.delete(node);
	}

	disconnect() {
		this.#nodes.clear();
		FakeIntersectionObserver.watching.delete(this);
	}

	reveal() {
		this.#callback(
			[...this.#nodes].map(
				(target) =>
					({
						isIntersecting: true,
						target,
					}) as IntersectionObserverEntry,
			),
			this as unknown as IntersectionObserver,
		);
	}
}

function voiceMessage({
	body = {},
	isOut = false,
}: {
	body?: Record<string, unknown>;
	isOut?: boolean;
}): ApiResponseMessage {
	const message = apiResponseMessageSchema.parse({
		messageId: "m1",
		conversationId: "100001:100002",
		senderId: isOut ? 100001 : 100002,
		timestamp: 1_700_000_000_000,
		type: "Audio",
		body: VOICE_BODY,
	});
	return {
		...message,
		body: { ...VOICE_BODY, ...body },
	} as ApiResponseMessage;
}

function stubWaveformBox(waveform: HTMLElement) {
	const box = {
		top: 0,
		left: WAVEFORM_LEFT,
		width: WAVEFORM_WIDTH,
		height: 20,
	};
	vi.spyOn(waveform, "getBoundingClientRect").mockReturnValue({
		...box,
		x: box.left,
		y: box.top,
		right: box.left + box.width,
		bottom: box.top + box.height,
		toJSON: () => box,
	});
}

export function partsOf(voice: HTMLElement) {
	const waveform = voice.querySelector<HTMLElement>(
		'[data-slot="voice-message-waveform"]',
	);
	const play = voice.querySelector<HTMLButtonElement>(
		'[data-slot="voice-message-play"]',
	);
	const bubble = voice.closest<HTMLElement>('[data-slot="message-bubble"]');
	if (waveform === null || play === null || bubble === null)
		throw new Error("Missing voice message parts");
	stubWaveformBox(waveform);
	return {
		voice,
		bubble,
		waveform,
		play,
		state: () => voice.dataset.state,
		time: () => voice.textContent?.trim(),
		bars: () => [...waveform.querySelectorAll<HTMLElement>("span")],
	};
}

export function renderVoice({
	body,
	isOut = false,
	status,
	onReply,
	onReact,
	onDelete,
	target,
}: {
	body?: Record<string, unknown>;
	isOut?: boolean;
	status?: "sent" | "pending" | "error";
	onReply?: () => void;
	onReact?: (reactionId: number) => void;
	onDelete?: () => void;
	target?: HTMLElement;
} = {}) {
	const rendered = render(Message, {
		target,
		props: {
			message: voiceMessage({ body, isOut }),
			isOut,
			isRead: null,
			indexInStack: 0,
			stackLength: 1,
			status,
			onReply,
			onReact,
			onDelete,
		},
	});
	const voice = rendered.container.querySelector<HTMLElement>(
		`[data-slot="message"] ${VOICE}`,
	);
	if (voice === null) throw new Error("Missing voice message");
	return {
		...rendered,
		...partsOf(voice),
		renew: (url: string) =>
			rendered.rerender({
				message: voiceMessage({ body: { ...body, url } }),
			}),
	};
}

export function observerOf(
	node: Element,
): IntersectionObserverInit | undefined {
	return [...FakeIntersectionObserver.watching].find((observer) =>
		observer.watches(node),
	)?.options;
}

export function revealVoices() {
	for (const observer of [...FakeIntersectionObserver.watching])
		observer.reveal();
	flushSync();
}

export async function settled() {
	await new Promise((resolve) => setTimeout(resolve, 0));
	flushSync();
}

export function nextFrame() {
	for (const { run } of frames.splice(0)) run();
	flushSync();
}

export async function playTo({
	play,
	seconds,
}: {
	play: HTMLButtonElement;
	seconds: number;
}) {
	await fireEvent.click(play);
	await settled();
	audio.currentTime = seconds;
	nextFrame();
}

export function at(share: number): number {
	return WAVEFORM_LEFT + share * WAVEFORM_WIDTH;
}

export function pointer({
	target,
	type,
	pointerType = "mouse",
	x,
	y = 10,
}: {
	target: Element;
	type: string;
	pointerType?: string;
	x: number;
	y?: number;
}) {
	target.dispatchEvent(pointerEvent(type, { pointerType, x, y }));
	flushSync();
}

export function press({ target, key }: { target: Element; key: string }) {
	const event = new KeyboardEvent("keydown", {
		key,
		bubbles: true,
		cancelable: true,
	});
	target.dispatchEvent(event);
	flushSync();
	return event;
}

export function position(): number {
	return player.voicePlayback.positionOf(KEY);
}

export function solidBars(bars: HTMLElement[]): boolean[] {
	return bars.map(
		(bar) =>
			bar.classList.contains("bg-black") && !bar.classList.contains(DIM),
	);
}

export function splitAt(played: number): boolean[] {
	return Array.from({ length: BAR_COUNT }, (_, bar) => bar < played);
}

export function useVoiceMessage(): void {
	beforeEach(() => {
		runningOn("windows");
		vi.stubGlobal("IntersectionObserver", FakeIntersectionObserver);
		vi.spyOn(Element.prototype, "clientWidth", "get").mockImplementation(
			function (this: Element) {
				return this.getAttribute("data-slot") ===
					"voice-message-waveform"
					? WAVEFORM_WIDTH
					: 0;
			},
		);
		Element.prototype.setPointerCapture = capture;
		loadVoice.mockReset().mockResolvedValue(LOADED);
	});

	afterEach(() => {
		cleanup();
		player.voicePlayback.forget();
		frames.splice(0);
		Object.assign(audio, { src: "", currentTime: 0, paused: true });
		recording.phase = "idle";
		direction.current = "ltr";
		FakeIntersectionObserver.watching.clear();
		vi.clearAllMocks();
		vi.restoreAllMocks();
		vi.unstubAllGlobals();
		resetPlatform();
	});
}

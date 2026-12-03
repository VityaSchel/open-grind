import { encode } from "@msgpack/msgpack";
import { expect, type Locator, type Page } from "@playwright/test";

import type { SupportedPlatform } from "../../src/lib/platform/os";
import type {
	VoiceEvent,
	VoiceRefusal,
	VoiceStart,
} from "../../src/lib/platform/voice-recorder";
import {
	animationsFinished,
	DEMO_CONVERSATION,
	FIRST_ROUTE_COMPILE_MS,
	installTauriShim,
} from "./app";
import { type DemoRequest, recordDemoRequests } from "./demo-faults";
import { TrustedFingers } from "./profile-pager";

export const COMPOSER = '[data-slot="message-composer"]';
export const RECORDER = '[data-slot="voice-recorder"]';
export const RECORDED_MEDIA_ID = 940_001;
const RECORDED_MS = 2500;
const RECORDING_BAR = '[data-slot="voice-recording-bar"]';
const LONG_ENOUGH_TO_SEND = /^0:(?!00,[0-4])/;
const BRIDGE_MODULE = /\/src\/lib\/platform\/voice-recorder\.ts(\?.*)?$/;
const SEND_PATH = "/v4/chat/message/send";

export type Point = { x: number; y: number };

export type VoiceCall = {
	command: string;
	attempt?: string | null;
	showing?: boolean;
};

declare global {
	interface Window {
		__voiceCalls: VoiceCall[];
		__voiceOpening: PromiseWithResolvers<void>;
		__emitVoiceEvent: (event: VoiceEvent) => void;
	}
}

type FakedInternals = {
	transformCallback: (callback: (message: unknown) => void) => number;
	invoke: (
		command: string,
		args?: unknown,
		options?: unknown,
	) => Promise<unknown>;
};

async function useNativeBridgeInDemo(page: Page): Promise<void> {
	await page.route(BRIDGE_MODULE, async (route) => {
		const response = await route.fetch();
		const source = await response.text();
		if (!source.includes("__DEMO__"))
			throw new Error("the voice bridge no longer has the demo seam");
		await route.fulfill({
			response,
			body: `const __DEMO__ = false;${source}`,
		});
	});
}

async function installNativeRecorder(
	page: Page,
	{ start }: { start: VoiceStart },
): Promise<void> {
	const uploadResponse = encode({
		status: 200,
		body: new TextEncoder().encode(
			JSON.stringify({
				mediaId: RECORDED_MEDIA_ID,
				url: "https://example.com/voice.aac",
				mediaHash: "voice",
			}),
		),
	});
	const answers: Record<string, unknown> = {
		voice_start: start,
		voice_begin: true,
		voice_finish: { durationMs: RECORDED_MS },
		voice_upload: Buffer.from(uploadResponse).toString("base64"),
		voice_cancel: null,
		voice_pong: "recording",
	};
	await page.addInitScript((answers) => {
		const internals = (
			window as unknown as { __TAURI_INTERNALS__: FakedInternals }
		).__TAURI_INTERNALS__;
		const callbacks = new Map<number, (message: unknown) => void>();
		let channel = { id: 0, sent: 0 };

		internals.transformCallback = (callback) => {
			const id = callbacks.size + 1;
			callbacks.set(id, callback);
			return id;
		};
		const passThrough = internals.invoke;
		internals.invoke = (command, args, options) => {
			if (!(command in answers))
				return passThrough(command, args, options);
			const { onEvent, ...call } = args as Omit<VoiceCall, "command"> & {
				onEvent?: { id: number };
			};
			if (onEvent !== undefined) channel = { id: onEvent.id, sent: 0 };
			window.__voiceCalls.push({ command, ...call });
			const answer = Promise.resolve(answers[command]);
			return command === "voice_start"
				? window.__voiceOpening.promise.then(() => answer)
				: answer;
		};
		window.__voiceCalls = [];
		window.__voiceOpening = Promise.withResolvers();
		window.__voiceOpening.resolve();
		window.__emitVoiceEvent = (message) =>
			callbacks.get(channel.id)?.({ index: channel.sent++, message });
	}, answers);
}

export async function boxOf(target: Locator) {
	const box = await target.boundingBox();
	if (box === null) throw new Error("Nothing to measure");
	return {
		...box,
		right: box.x + box.width,
		bottom: box.y + box.height,
		center: { x: box.x + box.width / 2, y: box.y + box.height / 2 },
	};
}

export class VoiceComposer {
	readonly microphone: Locator;
	readonly recorder: Locator;
	readonly bar: Locator;
	readonly hint: Locator;
	readonly cancelButton: Locator;
	readonly sendButton: Locator;
	readonly stopwatch: Locator;

	private constructor(
		private readonly page: Page,
		readonly fingers: TrustedFingers,
		private readonly requests: () => Promise<DemoRequest[]>,
	) {
		this.microphone = page.locator(
			`${COMPOSER} button[aria-label*="Record voice message"]`,
		);
		this.recorder = page.locator(RECORDER);
		this.bar = page.locator(RECORDING_BAR);
		this.hint = this.bar.getByText("Slide to cancel");
		this.cancelButton = this.bar.getByRole("button", { name: "Cancel" });
		this.sendButton = page.getByRole("button", {
			name: "Send voice message",
		});
		this.stopwatch = this.bar.getByRole("timer");
	}

	static async open(
		page: Page,
		{
			platform = "android",
			path = DEMO_CONVERSATION,
			refusal,
		}: {
			platform?: SupportedPlatform;
			path?: string;
			refusal?: VoiceRefusal;
		} = {},
	): Promise<VoiceComposer> {
		await installTauriShim(page, { platform });
		await installNativeRecorder(page, {
			start:
				refusal === undefined
					? { kind: "ready" }
					: { kind: "refused", reason: refusal },
		});
		await useNativeBridgeInDemo(page);
		const requests = await recordDemoRequests(page);
		await page.goto(path);
		const composer = new VoiceComposer(
			page,
			await TrustedFingers.attach(page),
			requests,
		);
		await composer.ready();
		return composer;
	}

	async ready(): Promise<void> {
		await this.microphone.waitFor({ timeout: FIRST_ROUTE_COMPILE_MS });
		await expect(this.microphone).toBeEnabled();
	}

	async press(target: Locator, { id = 1 } = {}): Promise<void> {
		const { center } = await boxOf(target);
		const landing = this.fingers.down({ id, ...center });
		await Promise.all([landing, this.fingers.lift({ id })]);
	}

	async recordLocked(): Promise<void> {
		await this.press(this.microphone);
		await this.cancelButton.waitFor();
		await this.#settled();
	}

	async recordHolding(): Promise<Point> {
		const { center } = await boxOf(this.microphone);
		await this.fingers.down({ id: 1, ...center });
		await this.hint.waitFor();
		await this.#settled();
		return center;
	}

	keepOpening(): Promise<void> {
		return this.page.evaluate(() => {
			window.__voiceOpening = Promise.withResolvers();
		});
	}

	finishOpening(): Promise<void> {
		return this.page.evaluate(() => window.__voiceOpening.resolve());
	}

	calls(): Promise<VoiceCall[]> {
		return this.page.evaluate(() => window.__voiceCalls);
	}

	async commands(): Promise<string[]> {
		return (await this.calls()).map(({ command }) => command);
	}

	emit(event: VoiceEvent): Promise<void> {
		return this.page.evaluate(
			(event) => window.__emitVoiceEvent(event),
			event,
		);
	}

	async sentMessages(): Promise<unknown[]> {
		return (await this.requests())
			.filter(({ path }) => path === SEND_PATH)
			.map(({ body }) => body);
	}

	async #settled(): Promise<void> {
		await animationsFinished(this.recorder, { subtree: true });
		await animationsFinished(this.bar);
		await expect(this.stopwatch).toHaveText(LONG_ENOUGH_TO_SEND);
	}
}

export function rises(values: number[]): boolean {
	return values.every(
		(value, index) => index === 0 || value >= values[index - 1]!,
	);
}

export function opacityOf(target: Locator): Promise<number> {
	return target.evaluate((element) => {
		let opacity = 1;
		for (
			let layer: Element | null = element;
			layer !== null;
			layer = layer.parentElement
		)
			opacity *= Number(getComputedStyle(layer).opacity);
		return opacity;
	});
}

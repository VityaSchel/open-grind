import { Generation } from "#lib/util/generation.ts";
import type {
	MessageDraft,
	OutboundMessage,
	SendFailure,
} from "#lib/model/messaging/messages.ts";
import type { FinishedVoice } from "#lib/platform/voice-recorder.ts";
import type { VoiceMessageToasts } from "./voice-message-toasts";
import type { Schedule, VoiceBridge } from "./voice-recording-bridge";
import type { NativeEnd } from "./voice-recording-problems";

export const HANDOVER_PATIENCE_MS = 1000;

export type SendMessages = (drafts: MessageDraft[]) => void | Promise<void>;

const underway = new Set<VoiceDelivery>();
const sessions = new Generation();

export function abandonDeliveries(): void {
	sessions.next();
	for (const delivery of underway) delivery.abandon();
}

export class VoiceDelivery {
	readonly #attempt: string;
	readonly #end: NativeEnd;
	readonly #bridge: VoiceBridge;
	readonly #toasts: VoiceMessageToasts;
	readonly #schedule: Schedule;
	readonly #session = sessions.current;
	#finished: Promise<FinishedVoice | null> = Promise.resolve(null);
	#message: Promise<OutboundMessage> | null = null;
	#abandoned = false;
	#stopWaiting = () => {};

	constructor({
		attempt,
		end,
		bridge,
		toasts,
		schedule,
	}: {
		attempt: string;
		end: NativeEnd;
		bridge: VoiceBridge;
		toasts: VoiceMessageToasts;
		schedule: Schedule;
	}) {
		this.#attempt = attempt;
		this.#end = end;
		this.#bridge = bridge;
		this.#toasts = toasts;
		this.#schedule = schedule;
	}

	stopCapture(): void {
		underway.add(this);
		this.#finished = this.#finish();
	}

	async handOver({
		sendMessages,
		durationMs,
	}: {
		sendMessages: SendMessages;
		durationMs: number;
	}): Promise<void> {
		this.#stopWaiting = this.#schedule({
			run: () =>
				this.#fail(
					new Error("The conversation never took the voice message"),
				),
			ms: HANDOVER_PATIENCE_MS,
		});
		try {
			await sendMessages([
				{
					outbound: () => this.#take(),
					onFailed: (failure) => this.#undelivered(failure),
					optimistic: {
						type: "Audio",
						body: {
							mediaId: 0,
							mediaHash: null,
							url: "",
							contentType: "audio/aac",
							length: Math.round(durationMs),
							expiresAt: null,
						},
					},
				},
			]);
		} catch (error) {
			console.error("Failed to send a voice message", error);
			this.#fail(error);
		}
	}

	abandon(): void {
		this.#abandoned = true;
		this.#stopWaiting();
		underway.delete(this);
		this.#bridge.cancelVoice(this.#attempt).catch((error: unknown) => {
			console.error("Failed to discard a voice message", error);
		});
	}

	#take(): Promise<OutboundMessage> {
		if (this.#message === null) {
			this.#stopWaiting();
			this.#message = this.#upload();
		}
		return this.#message;
	}

	async #finish(): Promise<FinishedVoice | null> {
		try {
			return await this.#bridge.finishVoice(this.#attempt);
		} catch (error) {
			console.error("Failed to finish a voice recording", error);
			return null;
		}
	}

	async #upload(): Promise<OutboundMessage> {
		const finished = await this.#finished;
		if (finished === null || finished.durationMs === 0)
			await this.#explainLoss();
		this.#throwIfAbandoned();
		try {
			const { mediaId } = await this.#bridge.uploadVoice(this.#attempt);
			this.#throwIfAbandoned();
			underway.delete(this);
			return { type: "Audio", body: { mediaId } };
		} catch (error) {
			console.error("Failed to upload a voice message", error);
			this.#fail(error);
			throw error;
		}
	}

	async #explainLoss(): Promise<void> {
		const problem = await this.#end.problem(this.#schedule);
		if (this.#abandoned) return;
		if (problem !== null) this.#toasts.showProblem(problem);
		this.abandon();
	}

	#undelivered({ error, visible }: SendFailure): void {
		if (visible || this.#abandoned || sessions.isStale(this.#session))
			return;
		this.#toasts.showSendFailure(error);
	}

	#fail(error: unknown): void {
		if (this.#abandoned) return;
		this.#toasts.showSendFailure(error);
		this.abandon();
	}

	#throwIfAbandoned(): void {
		if (this.#abandoned) throw new Error("The voice message is gone");
	}
}

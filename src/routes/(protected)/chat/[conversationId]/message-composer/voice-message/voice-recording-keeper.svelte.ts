import { createContext } from "svelte";

import type { MessageDraft } from "#lib/model/messaging/messages.ts";
import { type Schedule, scheduleTimeout } from "./voice-recording-bridge";
import { VoiceRecording } from "./voice-recording.svelte";

export const ADOPTION_PATIENCE_MS = 250;

export type VoiceComposerBinding = {
	conversationId: () => string;
	pressing: () => boolean;
	sendMessages: (drafts: MessageDraft[]) => void | Promise<void>;
};

type RecordingOptions = Omit<
	ConstructorParameters<typeof VoiceRecording>[0],
	"sendMessages" | "conversationId"
>;

export class VoiceRecordingKeeper {
	readonly recording: VoiceRecording;
	readonly #schedule: Schedule;
	#composer: VoiceComposerBinding | null = null;
	#destroyed = false;
	#stopWaiting = () => {};

	constructor({
		schedule = scheduleTimeout,
		...options
	}: RecordingOptions = {}) {
		this.#schedule = schedule;
		this.recording = new VoiceRecording({
			...options,
			schedule,
			sendMessages: (drafts) => this.#composer?.sendMessages(drafts),
			conversationId: () => this.#composer?.conversationId() ?? "",
		});
	}

	get pressing(): boolean {
		return this.#composer?.pressing() ?? false;
	}

	hold(composer: VoiceComposerBinding): () => void {
		this.#stopWaiting();
		this.#composer = composer;
		return () => this.#letGo(composer);
	}

	destroy(): void {
		this.#destroyed = true;
		this.#stopWaiting();
		this.recording.destroy();
	}

	#letGo(composer: VoiceComposerBinding): void {
		if (this.#composer !== composer || this.#destroyed) return;
		this.#composer = null;
		this.#stopWaiting = this.#schedule({
			run: () => this.recording.interrupt(),
			ms: ADOPTION_PATIENCE_MS,
		});
	}
}

export const [
	getVoiceRecordingKeeper,
	setVoiceRecordingKeeper,
	hasVoiceRecordingKeeper,
] = createContext<VoiceRecordingKeeper>();

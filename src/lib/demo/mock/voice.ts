import type { MediaUploadResponse } from "#lib/api/messaging/chat-media.ts";
import type {
	FinishedVoice,
	VoiceEvent,
	VoiceStanding,
	VoiceStart,
} from "#lib/platform/voice-recorder.ts";
import { SECOND } from "../config";
import { neverSettles, sceneMethodOutcome } from "../screenshot-scene";
import { hashFromSeed } from "./avatars";

const OPENING_MS = 0.15 * SECOND;
const UPLOADING_MS = 0.3 * SECOND;
const MAX_DURATION_MS = 65 * SECOND;
const LEVEL_EVERY_MS = 0.05 * SECOND;
const LOUD_SPEECH_RMS = 3200;

type DemoTake = {
	attempt: string;
	onEvent: (event: VoiceEvent) => void;
	beganAt: number | null;
	full: boolean;
	limit: ReturnType<typeof setTimeout> | undefined;
	levels: ReturnType<typeof setInterval> | undefined;
};

let take: DemoTake | null = null;
let uploadedVoiceMediaId = 930_000;
const finishedLengths = new Map<string, number>();
const uploadedLengths = new Map<number, number>();

function endTake(): DemoTake | null {
	const ended = take;
	take = null;
	clearTimeout(ended?.limit);
	clearInterval(ended?.levels);
	return ended;
}

async function sceneOr<T>({
	command,
	otherwise,
}: {
	command: string;
	otherwise: () => T | Promise<T>;
}): Promise<T> {
	const outcome = __SCREENSHOTS__ ? sceneMethodOutcome(command) : undefined;
	if (outcome === undefined) return otherwise();
	if ("pending" in outcome) return neverSettles();
	if ("error" in outcome)
		throw new Error("The scene failed a command", { cause: outcome.error });
	return outcome.answer as T;
}

export function demoStartVoice({
	attempt,
	onEvent,
}: {
	attempt: string;
	onEvent: (event: VoiceEvent) => void;
}): Promise<VoiceStart> {
	endTake()?.onEvent({ type: "ended", reason: "closed" });
	take = {
		attempt,
		onEvent,
		beganAt: null,
		full: false,
		limit: undefined,
		levels: undefined,
	};
	return sceneOr({
		command: "voice_start",
		otherwise: async () => {
			await new Promise((resolve) => setTimeout(resolve, OPENING_MS));
			return take?.attempt === attempt
				? { kind: "ready" }
				: { kind: "refused", reason: "canceled" };
		},
	});
}

export function demoBeginVoice(attempt: string): Promise<boolean> {
	if (take?.attempt !== attempt) return Promise.resolve(false);
	const begun = take;
	const { onEvent } = begun;
	const beganAt = performance.now();
	begun.beganAt = beganAt;
	if (!__SCREENSHOTS__)
		begun.levels = setInterval(
			() =>
				onEvent({
					type: "level",
					rms: speechRms(performance.now() - beganAt),
				}),
			LEVEL_EVERY_MS,
		);
	begun.limit = setTimeout(() => {
		clearInterval(begun.levels);
		begun.full = true;
		onEvent({ type: "limit" });
	}, MAX_DURATION_MS);
	const event = __SCREENSHOTS__
		? sceneMethodOutcome("voice_event")
		: undefined;
	if (event !== undefined && "answer" in event) {
		setTimeout(() => onEvent(event.answer as VoiceEvent));
	}
	return sceneOr({ command: "voice_begin", otherwise: () => true });
}

export function demoFinishVoice(
	attempt: string,
): Promise<FinishedVoice | null> {
	return sceneOr({
		command: "voice_finish",
		otherwise: () => {
			if (take?.attempt !== attempt) return null;
			const beganAt = endTake()?.beganAt ?? null;
			if (beganAt === null) return null;
			const durationMs = Math.min(
				Math.round(performance.now() - beganAt),
				MAX_DURATION_MS,
			);
			finishedLengths.set(attempt, durationMs);
			return { durationMs };
		},
	});
}

export function demoUploadVoice(attempt: string): Promise<MediaUploadResponse> {
	return sceneOr({
		command: "voice_upload",
		otherwise: async () => {
			const length = finishedLengths.get(attempt);
			finishedLengths.delete(attempt);
			if (length === undefined) throw new Error("No voice to upload");
			await new Promise((resolve) => setTimeout(resolve, UPLOADING_MS));
			const mediaId = uploadedVoiceMediaId++;
			uploadedLengths.set(mediaId, length);
			return {
				mediaId,
				url: voiceUrl(mediaId),
				mediaHash: hashFromSeed(`voice-${mediaId}`),
			};
		},
	});
}

export function demoCancelVoice(attempt: string | null): Promise<void> {
	if (attempt === null) finishedLengths.clear();
	else finishedLengths.delete(attempt);
	if (attempt === null || take?.attempt === attempt) endTake();
	return Promise.resolve();
}

export function demoAnswerVoicePing({
	attempt,
	showing,
}: {
	attempt: string;
	showing: boolean;
}): Promise<VoiceStanding> {
	if (take?.attempt !== attempt) return Promise.resolve("over");
	const { full } = take;
	if (!showing) endTake();
	const standing = full ? "full" : "recording";
	return Promise.resolve(showing ? standing : "over");
}

function speechRms(elapsedMs: number): number {
	const syllable = Math.abs(Math.sin(elapsedMs / 110));
	const phrase = Math.max(Math.sin(elapsedMs / 650), 0);
	return Math.round(LOUD_SPEECH_RMS * syllable * phrase);
}

function voiceUrl(mediaId: number): string {
	return `https://example.com/opengrind-demo-voice/${mediaId}.aac`;
}

export function demoVoiceMessage(mediaId: number) {
	return {
		type: "Audio" as const,
		body: {
			mediaId,
			mediaHash: null,
			url: voiceUrl(mediaId),
			contentType: "audio/aac",
			length: uploadedLengths.get(mediaId) ?? null,
			expiresAt: null,
		},
	};
}

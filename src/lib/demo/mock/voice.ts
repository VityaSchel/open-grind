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
				url: demoVoiceUrl({ mediaId }),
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

const DEMO_VOICE_HOST = "https://example.com/opengrind-demo-voice/";
const DEMO_SAMPLE_RATE = 8000;
const DEMO_FALLBACK_MS = 4000;

export function demoVoiceUrl({
	mediaId,
	lengthMs,
}: {
	mediaId: number;
	lengthMs?: number;
}): string {
	const length = lengthMs === undefined ? "" : `?ms=${lengthMs}`;
	return `${DEMO_VOICE_HOST}${mediaId}.aac${length}`;
}

function demoSpeech({
	seed,
	lengthMs,
}: {
	seed: number;
	lengthMs: number;
}): Int16Array {
	const count = Math.round((lengthMs / 1000) * DEMO_SAMPLE_RATE);
	const samples = new Int16Array(count);
	const pitch = 120 + (seed % 5) * 20;
	for (let index = 0; index < count; index++) {
		const seconds = index / DEMO_SAMPLE_RATE;
		const syllable = Math.abs(Math.sin(seconds * 7 + seed));
		const phrase = Math.max(Math.sin(seconds * 1.4 + seed * 2), 0.08);
		const voice =
			Math.sin(2 * Math.PI * pitch * seconds) +
			0.5 * Math.sin(2 * Math.PI * pitch * 2 * seconds) +
			0.25 * Math.sin(2 * Math.PI * pitch * 3 * seconds);
		samples[index] = Math.round(9000 * syllable * phrase * voice);
	}
	return samples;
}

function wave(samples: Int16Array): ArrayBuffer {
	const bytes = new ArrayBuffer(44 + samples.length * 2);
	const view = new DataView(bytes);
	const text = (at: number, value: string) => {
		for (let index = 0; index < value.length; index++)
			view.setUint8(at + index, value.charCodeAt(index));
	};
	text(0, "RIFF");
	view.setUint32(4, 36 + samples.length * 2, true);
	text(8, "WAVE");
	text(12, "fmt ");
	view.setUint32(16, 16, true);
	view.setUint16(20, 1, true);
	view.setUint16(22, 1, true);
	view.setUint32(24, DEMO_SAMPLE_RATE, true);
	view.setUint32(28, DEMO_SAMPLE_RATE * 2, true);
	view.setUint16(32, 2, true);
	view.setUint16(34, 16, true);
	text(36, "data");
	view.setUint32(40, samples.length * 2, true);
	samples.forEach((sample, index) =>
		view.setInt16(44 + index * 2, sample, true),
	);
	return bytes;
}

export function demoVoiceAudio(
	url: string,
): Promise<{ bytes: Uint8Array<ArrayBuffer>; type: string }> {
	if (!url.startsWith(DEMO_VOICE_HOST))
		return Promise.reject(new Error("Not a demo voice message"));
	const address = new URL(url);
	const mediaId = Number.parseInt(address.pathname.split("/").at(-1)!, 10);
	const lengthMs =
		Number(address.searchParams.get("ms")) ||
		uploadedLengths.get(mediaId) ||
		DEMO_FALLBACK_MS;
	const samples = demoSpeech({ seed: mediaId, lengthMs });
	return Promise.resolve({
		bytes: new Uint8Array(wave(samples)),
		type: "audio/wav",
	});
}

export function demoVoiceMessage({
	mediaId,
	lengthMs,
}: {
	mediaId: number;
	lengthMs?: number;
}) {
	return {
		type: "Audio" as const,
		body: {
			mediaId,
			mediaHash: null,
			url: demoVoiceUrl({ mediaId, lengthMs }),
			contentType: "audio/aac",
			length: lengthMs ?? uploadedLengths.get(mediaId) ?? null,
			expiresAt: null,
		},
	};
}

import {
	asMediaFailure,
	type MediaRemedy,
	remedyFor,
} from "#lib/platform/media-failure.ts";
import { readVoiceAudio } from "#lib/platform/voice-audio.ts";
import { adtsPrefix, LONGEST_VOICE_MS } from "./voice-bytes";
import { waveformLevels } from "./voice-shape";

export type LoadedVoice = {
	src: string;
	levels: number[] | null;
	durationMs: number | null;
};

export class VoiceLoadError extends Error {
	readonly remedy: MediaRemedy;

	constructor({ remedy, cause }: { remedy: MediaRemedy; cause: unknown }) {
		super("The voice message could not be loaded", { cause });
		this.remedy = remedy;
	}
}

const KEPT_VOICES = 24;
const DECODING_RATE = 16_000;

const loaded = new Map<string, Promise<LoadedVoice>>();
const sources = new Map<string, string>();
let forgotten = 0;

export function loadVoice({
	key,
	url,
	contentType,
	keep = () => false,
}: {
	key: string;
	url: string;
	contentType: string | null;
	keep?: (key: string) => boolean;
}): Promise<LoadedVoice> {
	const known = loaded.get(key);
	if (known !== undefined) {
		loaded.delete(key);
		loaded.set(key, known);
		return known;
	}
	const loading = read({ key, url, contentType }).catch((error: unknown) => {
		if (loaded.get(key) === loading) loaded.delete(key);
		throw error;
	});
	loaded.set(key, loading);
	evictBeyondLimit(keep);
	return loading;
}

export function forgetVoices(): void {
	forgotten++;
	for (const src of sources.values()) URL.revokeObjectURL(src);
	sources.clear();
	loaded.clear();
}

async function read({
	key,
	url,
	contentType,
}: {
	key: string;
	url: string;
	contentType: string | null;
}): Promise<LoadedVoice> {
	const startedAfter = forgotten;
	let audio;
	try {
		audio = await readVoiceAudio({ url, contentType });
	} catch (error) {
		throw new VoiceLoadError({
			remedy: remedyFor(asMediaFailure(error)),
			cause: error,
		});
	}
	const adts = adtsPrefix({
		bytes: audio.bytes,
		longestMs: LONGEST_VOICE_MS,
	});
	const bytes = adts?.bytes ?? audio.bytes;
	const decoded = adts !== null || __DEMO__ ? await decode(bytes) : null;
	if (startedAfter !== forgotten)
		throw new VoiceLoadError({
			remedy: "none",
			cause: new Error("Signed out while loading"),
		});
	const src = URL.createObjectURL(new Blob([bytes], { type: audio.type }));
	sources.set(key, src);
	return {
		src,
		levels:
			decoded === null ? null : waveformLevels(decoded.getChannelData(0)),
		durationMs:
			adts?.lengthMs ??
			(decoded === null ? null : decoded.duration * 1000),
	};
}

async function decode(
	bytes: Uint8Array<ArrayBuffer>,
): Promise<AudioBuffer | null> {
	try {
		const context = new OfflineAudioContext(1, 1, DECODING_RATE);
		return await context.decodeAudioData(bytes.slice().buffer);
	} catch (error) {
		console.error("Failed to draw a voice message's waveform", error);
		return null;
	}
}

function evictBeyondLimit(keep: (key: string) => boolean): void {
	for (const key of loaded.keys()) {
		if (loaded.size <= KEPT_VOICES) return;
		const src = sources.get(key);
		if (src === undefined || keep(key)) continue;
		loaded.delete(key);
		URL.revokeObjectURL(src);
		sources.delete(key);
	}
}

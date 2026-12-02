import { invoke } from "@tauri-apps/api/core";

import { demoVoiceAudio } from "#lib/demo/index.ts";

export type VoiceAudio = { bytes: Uint8Array<ArrayBuffer>; type: string };

const FALLBACK_TYPE = "audio/aac";

export async function readVoiceAudio({
	url,
	contentType,
}: {
	url: string;
	contentType: string | null;
}): Promise<VoiceAudio> {
	if (__DEMO__) return demoVoiceAudio(url);
	const bytes = await invoke<ArrayBuffer | number[]>("voice_message_audio", {
		url,
	});
	return { bytes: new Uint8Array(bytes), type: contentType ?? FALLBACK_TYPE };
}

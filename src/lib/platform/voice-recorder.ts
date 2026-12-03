import { Channel, invoke } from "@tauri-apps/api/core";
import z from "zod";

import {
	type MediaUploadResponse,
	mediaUploadResponseSchema,
} from "#lib/api/messaging/chat-media.ts";
import { decodeRestResponse, restInvokeError } from "#lib/api/transport.ts";
import {
	demoAnswerVoicePing,
	demoBeginVoice,
	demoCancelVoice,
	demoFinishVoice,
	demoStartVoice,
	demoUploadVoice,
} from "#lib/demo/index.ts";

const voiceRefusalSchema = z.enum([
	"permissionGranted",
	"permissionDeclined",
	"permissionBlocked",
	"noMicrophone",
	"muted",
	"busy",
	"hidden",
	"canceled",
	"signedOut",
	"failed",
]);

export type VoiceRefusal = z.infer<typeof voiceRefusalSchema>;

const voiceEndSchema = z.enum([
	"deviceLost",
	"interrupted",
	"silenced",
	"hidden",
	"signedOut",
	"unresponsive",
	"closed",
	"failed",
]);

export type VoiceEnd = z.infer<typeof voiceEndSchema>;

const voiceEventSchema = z.discriminatedUnion("type", [
	z.object({ type: z.literal("ping") }),
	z.object({ type: z.literal("level"), rms: z.int().nonnegative() }),
	z.object({ type: z.literal("limit") }),
	z.object({
		type: z.literal("ended"),
		reason: voiceEndSchema.catch("failed"),
	}),
]);

export type VoiceEvent = z.infer<typeof voiceEventSchema>;

const voiceStartSchema = z.discriminatedUnion("kind", [
	z.object({ kind: z.literal("ready") }),
	z.object({ kind: z.literal("refused"), reason: voiceRefusalSchema }),
]);

export type VoiceStart = z.infer<typeof voiceStartSchema>;

const voiceStandingSchema = z.enum(["recording", "full", "over"]);

export type VoiceStanding = z.infer<typeof voiceStandingSchema>;

const finishedVoiceSchema = z.object({ durationMs: z.int().nonnegative() });

export type FinishedVoice = z.infer<typeof finishedVoiceSchema>;

const UPLOAD_REQUEST = { method: "POST", path: "/v5/chat/media/upload" };

export async function startVoice({
	attempt,
	onEvent: receive,
}: {
	attempt: string;
	onEvent: (event: VoiceEvent) => void;
}): Promise<VoiceStart> {
	if (__DEMO__) return demoStartVoice({ attempt, onEvent: receive });
	const onEvent = new Channel<unknown>();
	onEvent.onmessage = (payload) => {
		const event = voiceEventSchema.safeParse(payload);
		if (event.success) receive(event.data);
	};
	const answer = voiceStartSchema.safeParse(
		await invoke("voice_start", { attempt, onEvent }),
	);
	return answer.success ? answer.data : { kind: "refused", reason: "failed" };
}

export async function beginVoice(attempt: string): Promise<boolean> {
	if (__DEMO__) return demoBeginVoice(attempt);
	return (await invoke("voice_begin", { attempt })) === true;
}

export async function finishVoice(
	attempt: string,
): Promise<FinishedVoice | null> {
	if (__DEMO__) return demoFinishVoice(attempt);
	const answer = finishedVoiceSchema.safeParse(
		await invoke("voice_finish", { attempt }),
	);
	return answer.success ? answer.data : null;
}

export async function uploadVoice(
	attempt: string,
): Promise<MediaUploadResponse> {
	if (__DEMO__) return demoUploadVoice(attempt);
	try {
		return decodeRestResponse({
			encoded: await invoke("voice_upload", { attempt }),
			requestInfo: UPLOAD_REQUEST,
		}).jsonParsed(mediaUploadResponseSchema);
	} catch (error) {
		throw restInvokeError({ error, requestInfo: UPLOAD_REQUEST });
	}
}

export async function cancelVoice(attempt: string | null): Promise<void> {
	if (__DEMO__) return demoCancelVoice(attempt);
	await invoke("voice_cancel", { attempt });
}

export async function answerVoicePing({
	attempt,
	showing,
}: {
	attempt: string;
	showing: boolean;
}): Promise<VoiceStanding> {
	if (__DEMO__) return demoAnswerVoicePing({ attempt, showing });
	const answer = voiceStandingSchema.safeParse(
		await invoke("voice_pong", { attempt, showing }),
	);
	return answer.success ? answer.data : "over";
}

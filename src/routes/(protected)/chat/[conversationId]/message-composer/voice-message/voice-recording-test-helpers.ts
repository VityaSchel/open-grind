import { afterEach, beforeEach, vi } from "vitest";

import type { MediaUploadResponse } from "#lib/api/messaging/chat-media.ts";
import type { MessageDraft } from "#lib/model/messaging/messages.ts";
import type {
	FinishedVoice,
	VoiceEvent,
	VoiceRefusal,
	VoiceStanding,
	VoiceStart,
} from "#lib/platform/voice-recorder.ts";
import type { VoiceMessageToasts } from "./voice-message-toasts";
import type { VoiceBridge } from "./voice-recording-bridge";
import type { SendMessages } from "./voice-recording-delivery";
import { END_PATIENCE_MS } from "./voice-recording-problems";
import {
	MIN_VOICE_MS,
	type VoiceMode,
	VoiceRecording,
} from "./voice-recording.svelte";

export const LONG_ENOUGH = { durationMs: MIN_VOICE_MS };
export const UPLOADED: MediaUploadResponse = {
	mediaId: 77,
	url: "https://cdns.grindr.com/grindr/chat/voice.aac",
	mediaHash: "hash-77",
};

type Calls = {
	start: {
		attempt: string;
		onEvent: (event: VoiceEvent) => void;
		answer: PromiseWithResolvers<VoiceStart>;
	}[];
	begin: { attempt: string; answer: PromiseWithResolvers<boolean> }[];
	finish: {
		attempt: string;
		answer: PromiseWithResolvers<FinishedVoice | null>;
	}[];
	upload: {
		attempt: string;
		answer: PromiseWithResolvers<MediaUploadResponse>;
	}[];
	pong: {
		attempt: string;
		showing: boolean;
		answer: PromiseWithResolvers<VoiceStanding>;
	}[];
};

export function last<T>(calls: T[]): T {
	const call = calls.at(-1);
	if (call === undefined) throw new Error("nothing was called");
	return call;
}

const sendLikeAConversation: SendMessages = (drafts) => {
	for (const { outbound } of drafts)
		if (typeof outbound === "function") outbound().catch(() => {});
};

function createRecorder({
	conversationId = () => "1:2",
	sendMessages = sendLikeAConversation,
}: { conversationId?: () => string; sendMessages?: SendMessages } = {}) {
	const calls: Calls = {
		start: [],
		begin: [],
		finish: [],
		upload: [],
		pong: [],
	};
	const order: string[] = [];
	const asked = <TAnswer, TCall extends object>({
		name,
		calls: log,
		call,
	}: {
		name: string;
		calls: (TCall & { answer: PromiseWithResolvers<TAnswer> })[];
		call: TCall;
	}) => {
		const answer = Promise.withResolvers<TAnswer>();
		order.push(name);
		log.push({ ...call, answer });
		return answer.promise;
	};
	const bridge = {
		startVoice: ({ attempt, onEvent }) =>
			asked({
				name: "start",
				calls: calls.start,
				call: { attempt, onEvent },
			}),
		beginVoice: (attempt) =>
			asked({ name: "begin", calls: calls.begin, call: { attempt } }),
		finishVoice: (attempt) =>
			asked({ name: "finish", calls: calls.finish, call: { attempt } }),
		uploadVoice: (attempt) =>
			asked({ name: "upload", calls: calls.upload, call: { attempt } }),
		cancelVoice: vi.fn<VoiceBridge["cancelVoice"]>(() => {
			order.push("cancel");
			return Promise.resolve();
		}),
		answerVoicePing: ({ attempt, showing }) =>
			asked({
				name: "pong",
				calls: calls.pong,
				call: { attempt, showing },
			}),
	} satisfies VoiceBridge;
	const toasts = {
		showProblem: vi.fn<VoiceMessageToasts["showProblem"]>(),
		showSendFailure: vi.fn<VoiceMessageToasts["showSendFailure"]>(),
	};
	const haptic = vi.fn(() => {
		order.push("haptic");
	});
	const sent = vi.fn<SendMessages>((drafts) => {
		order.push("send");
		return sendMessages(drafts);
	});
	const recording = new VoiceRecording({
		bridge,
		sendMessages: sent,
		conversationId,
		toasts,
		haptic,
		now: () => Date.now(),
	});
	return { recording, bridge, calls, order, toasts, haptic, sent };
}

export type Recorder = ReturnType<typeof createRecorder>;

const opened: Recorder[] = [];

export function openRecorder(options?: Parameters<typeof createRecorder>[0]) {
	const recorder = createRecorder(options);
	opened.push(recorder);
	return recorder;
}

export function useRecorderClock(): void {
	beforeEach(() => {
		vi.useFakeTimers({ now: 1_800_000_000_000 });
		vi.spyOn(console, "error").mockImplementation(() => {});
	});

	afterEach(() => {
		for (const { recording } of opened.splice(0)) recording.destroy();
		vi.restoreAllMocks();
		vi.useRealTimers();
	});
}

export const settle = () => vi.advanceTimersByTimeAsync(0);

export async function startIn({
	recorder,
	mode,
}: {
	recorder: Recorder;
	mode: VoiceMode;
}) {
	void recorder.recording.start({ mode });
	await settle();
}

export async function answerReady({ calls }: Recorder) {
	last(calls.start).answer.resolve({ kind: "ready" });
	await settle();
}

export async function refuse({
	recorder,
	reason,
}: {
	recorder: Recorder;
	reason: VoiceRefusal;
}) {
	last(recorder.calls.start).answer.resolve({ kind: "refused", reason });
	await settle();
}

export async function acknowledgeBegin({
	recorder,
	begun = true,
}: {
	recorder: Recorder;
	begun?: boolean;
}) {
	last(recorder.calls.begin).answer.resolve(begun);
	await settle();
}

export async function answerFinish({
	recorder,
	finished,
}: {
	recorder: Recorder;
	finished: FinishedVoice | null;
}) {
	last(recorder.calls.finish).answer.resolve(finished);
	await settle();
}

export async function emit({
	recorder,
	event,
}: {
	recorder: Recorder;
	event: VoiceEvent;
}) {
	last(recorder.calls.start).onEvent(event);
	await settle();
}

export async function recordIn({
	recorder,
	mode,
}: {
	recorder: Recorder;
	mode: VoiceMode;
}) {
	await startIn({ recorder, mode });
	await answerReady(recorder);
	await acknowledgeBegin({ recorder });
}

export async function recordLongEnough({
	recorder,
	mode,
}: {
	recorder: Recorder;
	mode: VoiceMode;
}) {
	await recordIn({ recorder, mode });
	await vi.advanceTimersByTimeAsync(MIN_VOICE_MS);
}

export const waitForTheReason = () =>
	vi.advanceTimersByTimeAsync(END_PATIENCE_MS);

export function draftOf({ sent }: Recorder): MessageDraft {
	const draft = sent.mock.lastCall?.[0][0];
	if (draft === undefined) throw new Error("nothing was sent");
	return draft;
}

export function outboundOf(recorder: Recorder) {
	const { outbound } = draftOf(recorder);
	if (typeof outbound !== "function")
		throw new Error("not a deferred message");
	return outbound();
}

export const attemptOf = ({ calls }: Recorder) => last(calls.start).attempt;

export const modes = ["hold", "locked"] as const;

export const shownPhases = { hold: "holding", locked: "locked" } as const;

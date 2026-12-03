import {
	answerVoicePing,
	beginVoice,
	cancelVoice,
	finishVoice,
	startVoice,
	uploadVoice,
} from "#lib/platform/voice-recorder.ts";

export type VoiceBridge = {
	startVoice: typeof startVoice;
	beginVoice: typeof beginVoice;
	finishVoice: typeof finishVoice;
	uploadVoice: typeof uploadVoice;
	cancelVoice: typeof cancelVoice;
	answerVoicePing: typeof answerVoicePing;
};

export type Schedule = (delayed: { run: () => void; ms: number }) => () => void;

export const nativeBridge: VoiceBridge = {
	startVoice,
	beginVoice,
	finishVoice,
	uploadVoice,
	cancelVoice,
	answerVoicePing,
};

export const scheduleTimeout: Schedule = ({ run, ms }) => {
	const timer = setTimeout(run, ms);
	return () => clearTimeout(timer);
};

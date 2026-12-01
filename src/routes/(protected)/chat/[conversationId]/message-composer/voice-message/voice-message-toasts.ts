import { toast } from "svelte-sonner";

import { showErrorToast } from "#lib/api/error-toast.ts";
import { type PlainMessageKey, t } from "#lib/i18n/index.ts";
import { microphoneSettings } from "#lib/platform/app-settings.ts";

export const VOICE_MESSAGE_TOAST_ID = "voice-message";

export type VoiceProblem =
	| "permissionBlocked"
	| "noMicrophone"
	| "muted"
	| "busy"
	| "startFailed"
	| "deviceLost"
	| "interrupted"
	| "silenced"
	| "hidden"
	| "failed";

export type VoiceMessageToasts = {
	showProblem: (problem: VoiceProblem) => void;
	showSendFailure: (error: unknown) => void;
};

const problemMessageKeys = {
	permissionBlocked: "chat.composer.voiceMessage.errors.permissionBlocked",
	noMicrophone: "chat.composer.voiceMessage.errors.noMicrophone",
	muted: "chat.composer.voiceMessage.errors.muted",
	busy: "chat.composer.voiceMessage.errors.busy",
	startFailed: "chat.composer.voiceMessage.errors.startFailed",
	deviceLost: "chat.composer.voiceMessage.errors.deviceLost",
	interrupted: "chat.composer.voiceMessage.errors.interrupted",
	silenced: "chat.composer.voiceMessage.errors.silenced",
	hidden: "chat.composer.voiceMessage.errors.hidden",
	failed: "chat.composer.voiceMessage.errors.failed",
} as const satisfies Record<VoiceProblem, PlainMessageKey>;

let stopWaiting = () => {};

function showOnceVisible(show: () => void): void {
	stopWaiting();
	if (document.visibilityState === "visible") {
		show();
		return;
	}
	const waiting = new AbortController();
	stopWaiting = () => waiting.abort();
	document.addEventListener(
		"visibilitychange",
		() => {
			if (document.visibilityState !== "visible") return;
			stopWaiting();
			show();
		},
		{ signal: waiting.signal },
	);
}

function showProblemToast(problem: VoiceProblem): void {
	const openSettings =
		problem === "permissionBlocked" ? microphoneSettings() : null;
	toast.error(t(problemMessageKeys[problem]), {
		id: VOICE_MESSAGE_TOAST_ID,
		action: openSettings
			? {
					label: t("chat.composer.voiceMessage.errors.openSettings"),
					onClick: openSettings,
				}
			: undefined,
	});
}

function showSendFailureToast(error: unknown): void {
	showErrorToast({
		label: t("chat.composer.voiceMessage.errors.sendFailed"),
		error,
		id: VOICE_MESSAGE_TOAST_ID,
	});
}

export const voiceMessageToasts: VoiceMessageToasts = {
	showProblem: (problem) => showOnceVisible(() => showProblemToast(problem)),
	showSendFailure: (error) =>
		showOnceVisible(() => showSendFailureToast(error)),
};

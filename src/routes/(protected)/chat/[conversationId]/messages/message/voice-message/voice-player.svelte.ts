import { toast } from "svelte-sonner";

import { showErrorToast } from "#lib/api/error-toast.ts";
import { onSignOut } from "#lib/api/sign-out.ts";
import { t } from "#lib/i18n/index.ts";
import { CODECS_GUIDE } from "#lib/platform/codecs-guide.ts";
import { openExternalLink } from "#lib/platform/link-opener.ts";
import { currentPlatform } from "#lib/platform/os.ts";
import { canDecodeAac } from "#lib/platform/video-codecs.ts";
import { forgetVoices } from "./voice-loading";
import { VoicePlayback } from "./voice-playback.svelte";

function aacDecoderMissing(): boolean {
	switch (currentPlatform()) {
		case "linux":
			return !canDecodeAac();
		case "android":
		case "ios":
		case "macos":
		case "windows":
			return false;
	}
}

function reportPlaybackFailure(error: unknown): void {
	if (aacDecoderMissing()) {
		toast.error(t("chat.message.voice.errors.decoderMissing"), {
			action: {
				label: t("chat.message.voice.errors.codecsGuide"),
				onClick: () => openExternalLink(CODECS_GUIDE),
			},
		});
		return;
	}
	showErrorToast({ label: t("chat.message.voice.errors.playFailed"), error });
}

export const voicePlayback = new VoicePlayback({
	onFailure: reportPlaybackFailure,
});

onSignOut(() => {
	voicePlayback.forget();
	forgetVoices();
	return Promise.resolve();
});

if (typeof document !== "undefined")
	document.addEventListener("visibilitychange", () => {
		if (document.visibilityState === "hidden") voicePlayback.pause();
	});

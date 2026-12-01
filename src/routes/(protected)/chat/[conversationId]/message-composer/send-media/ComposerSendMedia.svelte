<script lang="ts">
	import { t } from "#lib/i18n/index.ts";
	import { receiveKeyboardMedia } from "#lib/platform/keyboard-media.svelte.ts";
	import { discardStagedMedia } from "#lib/platform/media-file.ts";
	import { receiveMedia } from "#lib/platform/media-intake.svelte.ts";
	import type { PickedMedia } from "#lib/platform/media-picker.ts";
	import { getMessageComposerContext } from "../message-composer-context.svelte";
	import { getSendMediaOffer } from "./send-media-offer.svelte";

	const composer = getMessageComposerContext();
	const offer = getSendMediaOffer();

	offer.lend(composer);

	function receive(media: PickedMedia[]) {
		void offer.offer({ conversationId: composer().conversationId, media });
	}

	function refuse(media: PickedMedia[]) {
		void discardStagedMedia(media);
	}

	receiveMedia(() =>
		composer().disabled || composer().recording
			? null
			: { label: t("chat.composer.dropToSend"), videos: true, receive },
	);

	receiveKeyboardMedia(() => {
		const { disabled, recording } = composer();
		if (disabled) return null;
		const take = recording ? refuse : receive;
		return (media) => take([media]);
	});
</script>

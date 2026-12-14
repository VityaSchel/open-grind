<script lang="ts">
	import { conversationIdFor } from "#lib/chat/conversation-id.ts";
	import Button from "#lib/components/ui/button/button.svelte";
	import { t } from "#lib/i18n/index.ts";

	let {
		profileId,
		ourProfileId,
	}: { profileId: number; ourProfileId: number } = $props();

	const conversationId = $derived(
		conversationIdFor({ profileId, ourProfileId }),
	);
</script>

<Button
	variant="outline"
	size="lg"
	class="min-w-0 flex-1 justify-start bg-input/20!"
	href="/chat/{conversationId}"
>
	<span class="truncate font-normal text-muted-foreground"
		>{t("common.chat.writeMessage")}</span
	>
</Button>

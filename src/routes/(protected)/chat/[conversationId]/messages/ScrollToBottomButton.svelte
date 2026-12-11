<script lang="ts">
	import CaretDownIcon from "phosphor-svelte/lib/CaretDownIcon";

	import ScrollJumpButton from "#lib/components/shared/ScrollJumpButton.svelte";
	import { Badge } from "#lib/components/ui/badge/index.ts";
	import { formatInteger } from "#lib/i18n/format.ts";
	import { t } from "#lib/i18n/index.ts";
	import { getConversationState } from "../conversation-state.svelte";
	import { newerThanSeen } from "./newer-than-seen";

	let {
		onclick,
		seenMessageIds,
	}: { onclick: () => void; seenMessageIds: ReadonlySet<string> } = $props();

	const conversationState = $derived(getConversationState()());

	const unreadCount = $derived.by(() => {
		const { messages, ourProfileId } = conversationState;
		return newerThanSeen({ messages, seenMessageIds }).filter(
			({ senderId }) => senderId !== ourProfileId,
		).length;
	});
</script>

<ScrollJumpButton
	label={t("chat.messages.scrollToBottomButton.a11y.label")}
	class="absolute right-3 bottom-[calc(var(--composer-height)+--spacing(3))] z-2"
	{onclick}
>
	<CaretDownIcon />
	{#snippet badge()}
		{#if unreadCount > 0}
			<Badge
				class="pointer-events-none absolute -top-1.5 -right-1.5 min-w-5 px-count-badge"
			>
				{formatInteger(unreadCount)}
			</Badge>
		{/if}
	{/snippet}
</ScrollJumpButton>

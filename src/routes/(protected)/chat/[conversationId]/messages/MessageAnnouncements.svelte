<script lang="ts">
	import { onDestroy, untrack } from "svelte";

	import DisplayName from "#lib/components/profile/DisplayName.svelte";
	import { t } from "#lib/i18n/index.ts";
	import {
		previewFromMessage,
		quoteIsUserText,
		quoteLabel,
	} from "#lib/model/messaging/message-preview.ts";
	import { getConversationState } from "../conversation-state.svelte";
	import type { OptimisticMessage } from "../merge-messages";
	import { newerThanSeen } from "./newer-than-seen";

	const ANNOUNCEMENT_HELD_MS = 3000;

	type Announcement = { message: OptimisticMessage; failed: boolean };

	const conversationState = $derived(getConversationState()());

	let heardIds: ReadonlySet<string> = new Set(untrack(messageIds));
	let failedIds = untrack(failed);

	let announcements: Announcement[] = $state.raw([]);
	let clearing: ReturnType<typeof setTimeout> | undefined;

	onDestroy(() => clearTimeout(clearing));

	$effect(announceIncoming);
	$effect(announceFailures);

	function messageIds(): string[] {
		return conversationState.messages.map(({ messageId }) => messageId);
	}

	function failed(): ReadonlySet<string> {
		return new Set(
			conversationState.messages
				.filter(({ status }) => status === "error")
				.map(({ messageId }) => messageId),
		);
	}

	function announce(added: Announcement[]): void {
		if (added.length === 0) return;
		clearTimeout(clearing);
		announcements = [...untrack(() => announcements), ...added];
		clearing = setTimeout(() => (announcements = []), ANNOUNCEMENT_HELD_MS);
	}

	function announceIncoming(): void {
		const { messages, ourProfileId } = conversationState;
		const newer =
			heardIds.size === 0
				? messages
				: newerThanSeen({ messages, seenMessageIds: heardIds });
		const incoming = newer.filter(
			({ senderId, unsent }) => senderId !== ourProfileId && !unsent,
		);
		heardIds = new Set([...heardIds, ...messageIds()]);
		announce(
			incoming
				.toReversed()
				.map((message) => ({ message, failed: false })),
		);
	}

	function announceFailures(): void {
		const before = failedIds;
		failedIds = failed();
		announce(
			conversationState.messages
				.filter(
					({ messageId }) =>
						failedIds.has(messageId) && !before.has(messageId),
				)
				.map((message) => ({ message, failed: true })),
		);
	}
</script>

<div
	data-slot="message-announcements"
	aria-live="polite"
	class="sr-only select-none"
>
	{#each announcements as announcement (announcement)}
		{@const { message } = announcement}
		{#if announcement.failed}
			<p>{t("chat.message.status.notSent")}</p>
		{:else}
			{@const preview = previewFromMessage(message)}
			<p>
				<DisplayName name={conversationState.profile?.name ?? null} />
				<span translate={quoteIsUserText(preview) ? "no" : undefined}
					>{quoteLabel(preview)}</span
				>
			</p>
		{/if}
	{/each}
</div>

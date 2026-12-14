<script lang="ts">
	import { page } from "$app/state";
	import BellIcon from "phosphor-svelte/lib/BellIcon";
	import BellSimpleSlashIcon from "phosphor-svelte/lib/BellSimpleSlashIcon";
	import DotsThreeIcon from "phosphor-svelte/lib/DotsThreeIcon";
	import PushPinIcon from "phosphor-svelte/lib/PushPinIcon";
	import PushPinSlashIcon from "phosphor-svelte/lib/PushPinSlashIcon";
	import TrashIcon from "phosphor-svelte/lib/TrashIcon";

	import { getConversations } from "#lib/chat/conversations-context.svelte.ts";
	import FavoriteStar from "#lib/components/profile/FavoriteStar.svelte";
	import ProfileItem from "#lib/components/profile/ProfileItem.svelte";
	import ProfileRightNowIndicator from "#lib/components/profile/ProfileRightNowIndicator.svelte";
	import RelativeTimeDynamic from "#lib/components/shared/RelativeTimeDynamic.svelte";
	import SelectionCheck from "#lib/components/shared/SelectionCheck.svelte";
	import { Badge } from "#lib/components/ui/badge/index.ts";
	import { Button } from "#lib/components/ui/button/index.ts";
	import * as ContextMenu from "#lib/components/ui/context-menu/index.ts";
	import * as Item from "#lib/components/ui/item/index.ts";
	import { playHaptic } from "#lib/haptics.ts";
	import { t } from "#lib/i18n/index.ts";
	import Rich from "#lib/i18n/Rich.svelte";
	import {
		previewIsUserText,
		previewLabel,
	} from "#lib/model/messaging/message-preview.ts";
	import { dispatchContextMenu } from "#lib/platform/context-menu-key.ts";
	import { firedByTouch } from "#lib/platform/touch-origin.ts";
	import {
		type LongPressHandlers,
		longPressHandlers,
		menuLongPressSource,
	} from "#lib/util/long-press.ts";
	import type { Conversation } from "#lib/model/messaging/conversations.ts";
	import type { PagePoint } from "#lib/util/page-point.ts";
	import type { SelectionSet } from "#lib/util/selection.svelte.ts";

	let {
		conversation,
		selection = null,
		onEnterSelection,
		onRequestDelete,
	}: {
		conversation: Conversation;
		selection?: SelectionSet<string> | null;
		onEnterSelection?: () => void;
		onRequestDelete?: () => void;
	} = $props();

	const conversations = getConversations();

	const preview = $derived(conversation.data.preview);
	const participant = $derived(conversation.data.participants[0]);
	const previewText = $derived(previewLabel(preview));
	const previewUserText = $derived(previewIsUserText(preview));
	const conversationId = $derived(conversation.data.conversationId);
	const draft = $derived(conversations.drafts.get(conversationId));

	const active = $derived(page.params.conversationId === conversationId);
	const isSelected = $derived(selection?.has(conversationId) ?? false);

	let contextMenuUsed = $state(false);
	let contextMenuOpen = $state(false);
	let pressedByTouch = false;
	let deleteChosen = false;
	let trigger: HTMLElement | null = $state(null);

	function togglePinned() {
		void conversations.setPinned({
			conversationIds: [conversationId],
			pinned: !conversation.data.pinned,
		});
	}

	function toggleMuted() {
		void conversations.setMuted({
			conversationIds: [conversationId],
			muted: !conversation.data.muted,
		});
	}

	function toggleSelected() {
		selection?.toggle(conversationId);
	}

	function requestDeleteOnceMenuCloses() {
		if (!deleteChosen) return;
		deleteChosen = false;
		onRequestDelete?.();
	}
	function openMenuAt({ x, y }: PagePoint) {
		trigger?.dispatchEvent(
			new MouseEvent("contextmenu", {
				bubbles: true,
				cancelable: true,
				clientX: x,
				clientY: y,
			}),
		);
	}

	function triggerPressHandlers(): LongPressHandlers {
		switch (menuLongPressSource()) {
			case "holdTimer": {
				const { oncontextmenu: _ownMenu, ...hold } =
					longPressHandlers(openMenuAt);
				void _ownMenu;
				return hold;
			}
			case "contextMenu":
				return {
					onpointerdown: (event) =>
						(pressedByTouch = firedByTouch(event)),
					oncontextmenu: (event) =>
						(pressedByTouch = firedByTouch(event)),
				};
		}
	}

	const triggerPress = triggerPressHandlers();
</script>

{#snippet titleBadges()}
	{#if conversation.data.favorite}
		<FavoriteStar />
	{/if}
	<ProfileRightNowIndicator
		status={conversation.data.rightNow}
		iconClass="size-4"
	/>
	{#if conversation.data.muted}
		<BellSimpleSlashIcon
			weight="fill"
			class="size-4 shrink-0 text-muted-foreground"
		/>
		<span class="sr-only">{t("chat.conversations.row.a11y.muted")}</span>
	{/if}
{/snippet}

{#snippet selectedOverlay()}
	<div class="absolute inset-2 flex items-center justify-center">
		<SelectionCheck />
	</div>
{/snippet}

{#snippet menuButton()}
	<Button
		data-slot="conversation-actions"
		variant="secondary"
		size="icon-sm"
		aria-label={t("chat.conversations.row.a11y.actions")}
		aria-haspopup={onEnterSelection ? undefined : "menu"}
		aria-expanded={onEnterSelection ? undefined : contextMenuOpen}
		class="absolute end-3 top-1/2 size-8 -translate-y-1/2 transition-none not-focus-visible:sr-only @max-row:end-1.5 @max-row:top-auto @max-row:bottom-1.5 @max-row:size-7 @max-row:translate-y-0"
		onclick={(event) => dispatchContextMenu(event.currentTarget)}
	>
		<DotsThreeIcon weight="bold" />
	</Button>
{/snippet}

{#snippet row()}
	<ProfileItem
		{active}
		avatar={{
			mediaHash: participant?.primaryMediaHash ?? null,
			link: participant ? `/profile/${participant.profileId}` : undefined,
			overlay: isSelected ? selectedOverlay : undefined,
		}}
		title={{ value: conversation.data.name, badge: titleBadges }}
		onlineUntil={conversation.data.onlineUntil ?? participant?.onlineUntil}
		link="/chat/{conversationId}"
		selected={isSelected}
		onToggleSelected={selection ? toggleSelected : undefined}
		onLongPress={onEnterSelection}
		managedTabStops
		menuButton={selection ? undefined : menuButton}
	>
		{#snippet description()}
			<Item.Description
				translate={draft !== "" || previewUserText ? "no" : undefined}
				class={[
					"wrap-anywhere",
					{
						"font-medium text-white":
							draft === "" &&
							conversation.data.unreadCount > 0 &&
							!conversation.data.muted,
					},
				]}
			>
				{#if draft !== ""}
					<Rich key="chat.conversations.row.draft" {draft}>
						{#snippet draftPrefix(text)}<span
								data-slot="conversation-draft-prefix"
								class="font-bold text-primary"
								translate="yes">{text}</span
							>{/snippet}
					</Rich>
				{:else if previewText !== null}
					{previewText}
				{:else}
					<span
						class="font-normal tracking-tight text-muted-foreground italic"
					>
						{t("chat.conversations.row.previewUnavailable")}
					</span>
				{/if}
			</Item.Description>
		{/snippet}
		{#snippet actions()}
			<Item.Actions class="flex min-w-0 flex-col items-end gap-1">
				<span
					class="flex max-w-full items-center gap-1 font-medium text-muted-foreground"
				>
					{#if conversation.data.pinned}
						<PushPinIcon weight="fill" class="size-4 shrink-0" />
						<span class="sr-only"
							>{t("chat.conversations.row.a11y.pinned")}</span
						>
					{/if}
					<span class="truncate text-right">
						<RelativeTimeDynamic
							date={conversation.data.lastActivityTimestamp}
						/>
					</span>
				</span>
				{#if conversation.data.unreadCount > 0}
					<Badge
						variant={conversation.data.muted
							? "secondary"
							: "default"}
						class="px-count-badge @max-row:hidden"
					>
						<span class="flex">
							<Rich
								key="profile.miniCard.unreadCount"
								count={conversation.data.unreadCount}
							>
								{#snippet srOnly(text)}<span class="sr-only"
										>{text}</span
									>{/snippet}
							</Rich>
						</span>
					</Badge>
				{/if}
			</Item.Actions>
		{/snippet}
	</ProfileItem>
{/snippet}

{#if onEnterSelection}
	<div role="row">
		{@render row()}
	</div>
{:else}
	<ContextMenu.Root
		bind:open={contextMenuOpen}
		onOpenChange={(open) => {
			if (!open) return;
			contextMenuUsed = true;
			if (pressedByTouch) playHaptic("longPress");
		}}
	>
		<ContextMenu.Trigger
			role="row"
			class="rounded-2xl"
			bind:ref={trigger}
			{...triggerPress}
		>
			{@render row()}
		</ContextMenu.Trigger>
		{#if contextMenuUsed}
			<ContextMenu.Content
				class="w-48"
				onCloseAutoFocus={requestDeleteOnceMenuCloses}
			>
				<ContextMenu.Item onSelect={togglePinned}>
					{#if conversation.data.pinned}
						<PushPinSlashIcon weight="fill" class="size-5" />
						{t("chat.conversations.row.actions.unpin")}
					{:else}
						<PushPinIcon weight="fill" class="size-5" />
						{t("chat.conversations.row.actions.pin")}
					{/if}
				</ContextMenu.Item>
				<ContextMenu.Item onSelect={toggleMuted}>
					{#if conversation.data.muted}
						<BellIcon weight="fill" class="size-5" />
						{t("chat.conversations.row.actions.unmute")}
					{:else}
						<BellSimpleSlashIcon weight="fill" class="size-5" />
						{t("chat.conversations.row.actions.mute")}
					{/if}
				</ContextMenu.Item>
				<ContextMenu.Separator />
				<ContextMenu.Item
					variant="destructive"
					onSelect={() => (deleteChosen = true)}
				>
					<TrashIcon class="size-5" />
					{t("common.actions.delete")}
				</ContextMenu.Item>
			</ContextMenu.Content>
		{/if}
	</ContextMenu.Root>
{/if}

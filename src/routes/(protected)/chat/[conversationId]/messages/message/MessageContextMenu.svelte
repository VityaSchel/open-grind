<script lang="ts">
	import ArrowBendUpLeftIcon from "phosphor-svelte/lib/ArrowBendUpLeftIcon";
	import ArrowClockwiseIcon from "phosphor-svelte/lib/ArrowClockwiseIcon";
	import ArrowUUpLeftIcon from "phosphor-svelte/lib/ArrowUUpLeftIcon";
	import CopyIcon from "phosphor-svelte/lib/CopyIcon";
	import FlagIcon from "phosphor-svelte/lib/FlagIcon";
	import TrashIcon from "phosphor-svelte/lib/TrashIcon";
	import WarningCircleIcon from "phosphor-svelte/lib/WarningCircleIcon";
	import type { ComponentProps } from "svelte";

	import { copyToClipboard } from "#lib/api/error-copy.ts";
	import fireEmoji from "#lib/assets/emojis/fire/32px.png";
	import ContextMenu from "#lib/components/shared/ContextMenu.svelte";
	import ContextMenuPanel from "#lib/components/shared/ContextMenuPanel.svelte";
	import { Button } from "#lib/components/ui/button/index.ts";
	import { t } from "#lib/i18n/index.ts";
	import Rich from "#lib/i18n/Rich.svelte";
	import { screenReaderRunning } from "#lib/platform/screen-reader.svelte.ts";

	let {
		textContent,
		reactionAvailable,
		openedByKeyboard = false,
		onDelete,
		onUnsend,
		onRetry,
		onCopyError,
		onReply,
		onReport,
		onReact,
		...props
	}: ComponentProps<typeof ContextMenu> & {
		textContent?: string;
		reactionAvailable?: boolean;
		openedByKeyboard?: boolean;
		onDelete?: () => void;
		onUnsend?: () => void;
		onRetry?: () => void;
		onCopyError?: () => void;
		onReply?: () => void;
		onReport?: () => void;
		onReact?: (reactionId: number) => void;
	} = $props();

	// A screen reader keeps the double tap that reacts for itself.
	const doubleTapTaken = $derived(openedByKeyboard || screenReaderRunning());
</script>

<ContextMenu {...props}>
	{#snippet header()}
		{#if reactionAvailable}
			<span
				class={[
					"-mx-1.5 mt-1 mb-2 block text-center text-balance text-foreground/50 contain-inline-size text-shadow-sm",
					{
						hidden: doubleTapTaken,
						"can-hover:hidden": !doubleTapTaken,
					},
				]}
			>
				<Rich key="chat.message.contextMenu.doubleTapToReact">
					{#snippet fireIcon(text)}<img
							src={fireEmoji}
							alt={text}
							width="16"
							height="16"
							class="inline align-middle"
							draggable="false"
						/>{/snippet}
				</Rich>
			</span>
		{/if}
	{/snippet}
	<ContextMenuPanel label={t("chat.message.a11y.actions")}>
		{#snippet leading()}
			{#if reactionAvailable}
				<Button
					variant="ghost"
					size="icon-lg"
					role="menuitem"
					aria-label={t(
						"chat.message.contextMenu.a11y.reactWithFire",
					)}
					class={[
						"mt-1 mb-2 self-start rounded-full bg-black/80",
						{ "hidden can-hover:inline-flex": !doubleTapTaken },
					]}
					onclick={() => {
						onReact?.(1);
						props.onClose();
					}}
				>
					<img
						src={fireEmoji}
						alt=""
						width="20"
						height="20"
						draggable="false"
					/>
				</Button>
			{/if}
		{/snippet}
		{#if onReply}
			<Button
				variant="ghost"
				role="menuitem"
				onclick={() => {
					onReply();
					props.onClose();
				}}
			>
				<ArrowBendUpLeftIcon />
				{t("chat.message.contextMenu.reply")}
			</Button>
		{/if}
		{#if textContent !== undefined}
			<Button
				variant="ghost"
				role="menuitem"
				onclick={() => {
					void copyToClipboard({
						text: textContent,
						copiedMessage: t("chat.message.contextMenu.copied"),
					}).then(() => props.onClose());
				}}
			>
				<CopyIcon />
				{t("chat.message.contextMenu.copy")}
			</Button>
		{/if}
		{#if onRetry}
			<Button
				variant="ghost"
				role="menuitem"
				onclick={() => {
					onRetry();
					props.onClose();
				}}
			>
				<ArrowClockwiseIcon />
				{t("common.actions.retry")}
			</Button>
		{/if}
		{#if onCopyError}
			<Button
				variant="ghost"
				role="menuitem"
				onclick={() => {
					props.onClose();
					onCopyError();
				}}
			>
				<WarningCircleIcon />
				{t("common.actions.copyError")}
			</Button>
		{/if}
		{#if onDelete}
			<Button
				variant="ghost"
				role="menuitem"
				onclick={() => {
					onDelete();
					props.onClose();
				}}
			>
				<TrashIcon />
				{t("chat.message.contextMenu.deleteForMe")}
			</Button>
		{/if}
		{#if onUnsend}
			<Button
				variant="ghost"
				role="menuitem"
				onclick={() => {
					onUnsend();
					props.onClose();
				}}
			>
				<ArrowUUpLeftIcon />
				{t("chat.message.contextMenu.unsend")}
			</Button>
		{/if}
		{#if onReport}
			<Button
				variant="ghost"
				role="menuitem"
				onclick={() => {
					props.onClose();
					onReport();
				}}
			>
				<FlagIcon />
				{t("chat.message.contextMenu.report")}
			</Button>
		{/if}
	</ContextMenuPanel>
</ContextMenu>

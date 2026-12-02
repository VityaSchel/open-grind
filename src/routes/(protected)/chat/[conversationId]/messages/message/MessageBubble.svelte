<script lang="ts">
	import type { Snippet } from "svelte";

	import {
		getMessageContext,
		getMessageMetaContext,
		messageRef,
	} from "./context";
	import MessageTail from "./MessageTail.svelte";

	let {
		tone,
		inset = "text",
		widthPx,
		children,
	}: {
		tone: "sent" | "unsent";
		inset?: "text" | "even";
		widthPx?: number;
		children: Snippet;
	} = $props();

	const { lastInStack, isOut } = $derived(getMessageContext()());
	const { clone, adornments } = $derived(getMessageMetaContext()());

	const ref = messageRef();

	const sent = $derived(tone === "sent");
</script>

<div
	data-slot="message-bubble"
	class={[
		"relative w-fit shrink-0 overflow-visible rounded-xl select-text",
		{
			"max-w-100": widthPx === undefined,
			"max-w-full": widthPx !== undefined,
			"px-3 py-2": inset === "text",
			"p-2": inset === "even",
			"pointer-coarse:select-none": !clone,
			"rounded-es-none": lastInStack && !isOut,
			"rounded-ee-none": lastInStack && isOut,
			"text-black": sent,
			"bg-message-bubble-in": sent && !isOut,
			"bg-message-bubble-out": sent && isOut,
			"bg-muted text-muted-foreground italic": !sent,
		},
	]}
	style:width={widthPx === undefined ? undefined : `${widthPx}px`}
	{@attach ref}
>
	{#if lastInStack}
		<MessageTail
			{isOut}
			class={{
				"fill-message-bubble-in": sent && !isOut,
				"fill-message-bubble-out": sent && isOut,
				"fill-muted": !sent,
			}}
		/>
	{/if}
	{@render children()}
	{@render adornments?.()}
</div>

<script lang="ts">
	import * as Command from "#lib/components/ui/command/index.ts";
	import Rich from "#lib/i18n/Rich.svelte";
	import type { RichKeyWith } from "#lib/i18n/index.ts";
	import { commandCenterState } from "./command-center-state.svelte";

	let {
		icon,
		prefix,
		message,
	}: {
		icon: import("svelte").Snippet;
		prefix: string;
		message: RichKeyWith<{ prefix: "placeholder" }>;
	} = $props();

	function holdFieldFocus(event: Event) {
		event.preventDefault();
	}
</script>

{#snippet prefixCode()}
	<code
		class="rounded-xs bg-muted px-1 py-px font-mono group-data-selected/command-item:bg-background"
		translate="no"
	>
		{prefix}
	</code>
{/snippet}

<Command.Item
	class="text-muted-foreground"
	onpointerdown={holdFieldFocus}
	onmousedown={holdFieldFocus}
	onSelect={() => (commandCenterState.query = prefix)}
>
	{@render icon()}
	<span><Rich key={message} prefix={prefixCode} /></span>
</Command.Item>

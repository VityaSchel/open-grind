<script lang="ts">
	import { expoOut } from "svelte/easing";

	import { Button } from "#lib/components/ui/button/index.ts";
	import { Spinner } from "#lib/components/ui/spinner/index.ts";
	import { t } from "#lib/i18n/index.ts";
	import { fly } from "#lib/util/reduced-motion.ts";
	import { bottomChrome } from "#lib/util/screen-chrome.svelte.ts";

	let {
		saving,
		disabled = false,
		type = "button",
		onclick,
	}: {
		saving: boolean;
		disabled?: boolean;
		type?: "button" | "submit";
		onclick: () => void;
	} = $props();
</script>

<div
	data-slot="save-changes-bar"
	class="sticky bottom-[calc(var(--content-pb)+var(--bar-content-gap))] z-10 -mx-4 mt-auto -mb-18 px-4 pb-3"
	transition:fly={{ y: 80, duration: 300, easing: expoOut }}
	{@attach bottomChrome}
>
	<Button
		{type}
		size="lg"
		class="h-[max(--spacing(12),1lh+--spacing(2))] w-full text-base"
		disabled={disabled || saving}
		aria-busy={saving}
		{onclick}
	>
		{#if saving}
			<Spinner class="size-5" aria-hidden="true" />
		{/if}
		{t("shell.saveChangesBar.save")}
	</Button>
</div>

<script lang="ts">
	import { page } from "$app/state";

	import { softKeyboardShrinksPage } from "#lib/platform/soft-keyboard.svelte.ts";
	import { childSafetyBarShown } from "./child-safety";
	import ChildSafetyGuide from "./ChildSafetyGuide.svelte";
	import ChildSafetyReportButton from "./ChildSafetyReportButton.svelte";

	let guideOpen = $state(false);

	const shown = $derived(childSafetyBarShown({ routeId: page.route.id }));
	const floating = $derived(shown && !softKeyboardShrinksPage());

	$effect(() => {
		if (!floating) return;
		document.documentElement.toggleAttribute("data-child-safety-bar", true);
		return () =>
			document.documentElement.removeAttribute("data-child-safety-bar");
	});
</script>

{#if shown}
	<ChildSafetyGuide bind:open={guideOpen} />
	{#if floating}
		<div
			data-slot="child-safety-bar"
			class="pointer-events-none fixed inset-x-0 bottom-[calc(var(--content-pb)-var(--child-safety-bar-height))] z-50 flex h-(--child-safety-bar-height) items-center px-safe-4"
		>
			<ChildSafetyReportButton
				class="pointer-events-auto mx-auto max-w-120"
				onclick={() => (guideOpen = true)}
			/>
		</div>
	{/if}
{/if}

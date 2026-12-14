<script lang="ts">
	import PaperclipIcon from "phosphor-svelte/lib/PaperclipIcon";
	import { expoOut } from "svelte/easing";

	import ComposerButton from "#lib/components/shared/ComposerButton.svelte";
	import { t } from "#lib/i18n/index.ts";
	import { scale } from "#lib/util/reduced-motion.ts";
	import { getMessageComposerContext } from "../message-composer-context.svelte";

	let {
		onClick,
		ref = $bindable(null),
	}: { onClick?: () => void; ref?: HTMLElement | null } = $props();

	const { disabled } = $derived(getMessageComposerContext()());
</script>

<div
	data-slot="composer-attachments-trigger"
	class={[
		"absolute inset-e-[calc(--spacing(3.5)+var(--icon-unit)*5)] bottom-0",
		{ "pointer-events-none": disabled },
	]}
	transition:scale={{ duration: 400, easing: expoOut, start: 0 }}
>
	<ComposerButton
		bind:ref
		class="focus-ring-icon relative ps-(--icon-start) pe-1.5 [--icon-size:calc(var(--icon-unit)*5.5)] [--icon-start:--spacing(2)]"
		aria-label={t("chat.composer.attachments.a11y.add")}
		onclick={() => {
			onClick?.();
		}}
		{disabled}
	>
		{#snippet icon({ ...props })}
			<PaperclipIcon {...props} class="size-5.5" />
		{/snippet}
	</ComposerButton>
</div>

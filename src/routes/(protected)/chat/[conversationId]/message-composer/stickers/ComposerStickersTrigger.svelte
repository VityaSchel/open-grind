<script lang="ts">
	import StickerIcon from "phosphor-svelte/lib/StickerIcon";

	import ComposerButton from "#lib/components/shared/ComposerButton.svelte";
	import { t } from "#lib/i18n/index.ts";
	import { getMessageComposerContext } from "../message-composer-context.svelte";

	let {
		onClick,
		ref = $bindable(null),
	}: { onClick: () => void; ref?: HTMLElement | null } = $props();

	const { disabled } = $derived(getMessageComposerContext()());
</script>

<ComposerButton
	bind:ref
	class="focus-ring-icon inset-s-0 rounded-s-composer ps-(--icon-start) pe-1.5 [--icon-size:calc(var(--icon-unit)*5.5)] [--icon-start:--spacing(2.75)]"
	aria-label={t("chat.composer.stickers.a11y.open")}
	onclick={onClick}
	{disabled}
>
	{#snippet icon({ ...props })}
		<StickerIcon {...props} class="size-5.5" />
	{/snippet}
</ComposerButton>

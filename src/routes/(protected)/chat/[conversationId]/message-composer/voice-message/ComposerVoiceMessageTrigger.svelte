<script lang="ts">
	import MicrophoneIcon from "phosphor-svelte/lib/MicrophoneIcon";

	import PrimaryComposerButton from "#lib/components/shared/PrimaryComposerButton.svelte";
	import { t } from "#lib/i18n/index.ts";
	import type { VoiceGesture } from "./voice-gesture.svelte";

	let {
		covered,
		recording,
		disabled,
		handlers,
		ref = $bindable(null),
	}: {
		covered: boolean;
		recording: boolean;
		disabled: boolean;
		handlers: VoiceGesture["handlers"];
		ref?: HTMLElement | null;
	} = $props();
</script>

<div
	data-slot="voice-message-trigger"
	data-state={covered ? "covered" : "visible"}
	class={{ "opacity-0": covered }}
>
	<PrimaryComposerButton
		bind:ref
		aria-label={t("chat.composer.voiceMessage.a11y.record")}
		aria-hidden={recording ? true : undefined}
		tabindex={recording ? -1 : undefined}
		class="focus-ring-icon touch-none ps-(--icon-start) [--icon-start:0px] active:not-aria-[haspopup]:translate-y-0"
		{disabled}
		keepsSoftKeyboardUp
		onkeydown={(event: KeyboardEvent) => {
			if (event.repeat) event.preventDefault();
		}}
		{...handlers}
	>
		{#snippet icon({ ...props })}
			<MicrophoneIcon weight="fill" {...props} />
		{/snippet}
	</PrimaryComposerButton>
</div>

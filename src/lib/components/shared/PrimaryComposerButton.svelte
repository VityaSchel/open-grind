<script lang="ts">
	import { expoOut } from "svelte/easing";
	import { fade } from "svelte/transition";

	import ComposerButton from "./ComposerButton.svelte";
	import { holdsFieldFocus } from "./holds-field-focus";

	let {
		class: className,
		ref = $bindable(null),
		keepsSoftKeyboardUp = false,
		...props
	}: import("svelte").ComponentProps<typeof ComposerButton> & {
		keepsSoftKeyboardUp?: boolean;
	} = $props();
</script>

<div class="block" transition:fade={{ duration: 400, easing: expoOut }}>
	<ComposerButton
		bind:ref
		{...props}
		class={[
			"absolute inset-e-0 bottom-0 rounded-e-composer pe-3",
			className,
		]}
		{@attach keepsSoftKeyboardUp && holdsFieldFocus}
	/>
</div>

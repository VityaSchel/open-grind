<script lang="ts">
	import { AlertDialog as AlertDialogPrimitive } from "bits-ui";

	import { dismissOnBackGesture } from "#lib/platform/back-gesture-event.svelte.ts";

	let {
		open = $bindable(false),
		dismissible = true,
		...restProps
	}: Omit<AlertDialogPrimitive.RootProps, "onOpenChange"> & {
		dismissible?: boolean;
	} = $props();

	function requestOpen(next: boolean) {
		if (next || dismissible) open = next;
	}

	dismissOnBackGesture({
		active: () => open,
		dismiss: () => requestOpen(false),
	});
</script>

<AlertDialogPrimitive.Root bind:open={() => open, requestOpen} {...restProps} />

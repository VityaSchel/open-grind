<script lang="ts">
	import { DropdownMenu as DropdownMenuPrimitive } from "bits-ui";
	import type { ComponentProps } from "svelte";

	import { inertWhileClosing } from "#lib/util/inert-while-closing.ts";
	import { overlayCollisionPadding } from "#lib/util/overlay-collision-padding.svelte.ts";
	import { cn, type WithoutChildrenOrChild } from "#lib/util/utils.ts";
	import DropdownMenuPortal from "./dropdown-menu-portal.svelte";

	let {
		ref = $bindable(null),
		sideOffset = 4,
		align = "start",
		collisionPadding,
		portalProps,
		class: className,
		...restProps
	}: DropdownMenuPrimitive.ContentProps & {
		portalProps?: WithoutChildrenOrChild<
			ComponentProps<typeof DropdownMenuPortal>
		>;
	} = $props();

	$effect(() => {
		if (ref) return inertWhileClosing(ref);
	});
</script>

<DropdownMenuPortal {...portalProps}>
	<DropdownMenuPrimitive.Content
		bind:ref
		data-slot="dropdown-menu-content"
		{sideOffset}
		{align}
		collisionPadding={collisionPadding ?? overlayCollisionPadding()}
		class={cn(
			"z-popover max-h-(--bits-floating-available-height) w-(--bits-dropdown-menu-anchor-width) min-w-48 overflow-x-hidden overflow-y-auto rounded-xl bg-popover p-1.5 text-popover-foreground shadow-lg ring-1 ring-foreground/5 duration-100 outline-none data-[side=bottom]:slide-in-from-top-2 data-[side=inline-end]:slide-in-from-left-2 data-[side=inline-start]:slide-in-from-right-2 data-[side=left]:slide-in-from-right-2 data-[side=right]:slide-in-from-left-2 data-[side=top]:slide-in-from-bottom-2 dark:ring-foreground/10 data-open:animate-in data-open:fade-in-0 data-open:zoom-in-95 data-closed:animate-out data-closed:overflow-hidden data-closed:fade-out-0 data-closed:zoom-out-95",
			className,
		)}
		{...restProps}
	/>
</DropdownMenuPortal>

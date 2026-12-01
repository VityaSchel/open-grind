<script lang="ts">
	import { AlertDialog as AlertDialogPrimitive } from "bits-ui";
	import type { ComponentProps } from "svelte";
	import type { ClassValue } from "svelte/elements";

	import ModalPresence from "#lib/components/shared/ModalPresence.svelte";
	import ScreenChromeCover from "#lib/components/shared/ScreenChromeCover.svelte";
	import { focusOnOpen } from "#lib/components/ui/dialog/open-auto-focus.ts";
	import { exemptToastsFromDismissal } from "#lib/util/toast-interaction.ts";
	import {
		cn,
		type WithoutChild,
		type WithoutChildrenOrChild,
	} from "#lib/util/utils.ts";
	import AlertDialogOverlay from "./alert-dialog-overlay.svelte";
	import AlertDialogPortal from "./alert-dialog-portal.svelte";

	let {
		ref = $bindable(null),
		class: className,
		overlayClass,
		size = "default",
		portalProps,
		preventOverflowTextSelection = false,
		onInteractOutside,
		onOpenAutoFocus,
		children,
		...restProps
	}: WithoutChild<AlertDialogPrimitive.ContentProps> & {
		overlayClass?: ClassValue;
		size?: "default" | "sm";
		portalProps?: WithoutChildrenOrChild<
			ComponentProps<typeof AlertDialogPortal>
		>;
	} = $props();
</script>

<AlertDialogPortal {...portalProps}>
	<AlertDialogOverlay class={overlayClass} />
	<AlertDialogPrimitive.Content
		bind:ref
		data-slot="alert-dialog-content"
		data-size={size}
		class={cn(
			"group/alert-dialog-content fixed top-1/2 left-[calc(50%+(var(--safe-area-left)-var(--safe-area-right))/2)] z-50 grid max-h-[calc(var(--screen-safe)-2rem)] w-[calc(100%-var(--safe-area-left)-var(--safe-area-right))] -translate-x-1/2 -translate-y-1/2 gap-6 overflow-auto rounded-4xl bg-popover p-6 text-popover-foreground shadow-xl ring-1 ring-foreground/5 transition-none duration-100 outline-none data-[size=default]:max-w-xs data-[size=sm]:max-w-xs data-[size=default]:sm:max-w-md dark:ring-foreground/10 data-open:animate-in data-open:fade-in-0 data-open:zoom-in-95 data-closed:animate-out data-closed:fade-out-0 data-closed:zoom-out-95",
			className,
		)}
		{preventOverflowTextSelection}
		onInteractOutside={exemptToastsFromDismissal(onInteractOutside)}
		onOpenAutoFocus={focusOnOpen({
			content: () => ref,
			fallback: "library",
			onOpenAutoFocus,
		})}
		{...restProps}
	>
		<ModalPresence />
		<ScreenChromeCover />
		{@render children?.()}
	</AlertDialogPrimitive.Content>
</AlertDialogPortal>

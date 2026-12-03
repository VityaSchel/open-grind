<script lang="ts" module>
	export type Side = "top" | "right" | "bottom" | "left";
</script>

<script lang="ts">
	import { Dialog as SheetPrimitive } from "bits-ui";
	import XIcon from "phosphor-svelte/lib/XIcon";
	import type { Snippet } from "svelte";
	import type { ComponentProps } from "svelte";

	import ModalPresence from "#lib/components/shared/ModalPresence.svelte";
	import { Button } from "#lib/components/ui/button/index.ts";
	import { focusOnOpen } from "#lib/components/ui/dialog/open-auto-focus.ts";
	import { t } from "#lib/i18n/index.ts";
	import { exemptToastsFromDismissal } from "#lib/util/toast-interaction.ts";
	import { cn, type WithoutChildrenOrChild } from "#lib/util/utils.ts";
	import SheetOverlay from "./sheet-overlay.svelte";
	import SheetPortal from "./sheet-portal.svelte";

	let {
		ref = $bindable(null),
		class: className,
		side = "right",
		showCloseButton,
		preventOverflowTextSelection = false,
		portalProps,
		children,
		onInteractOutside,
		onOpenAutoFocus,
		...restProps
	}: WithoutChildrenOrChild<SheetPrimitive.ContentProps> & {
		portalProps?: WithoutChildrenOrChild<
			ComponentProps<typeof SheetPortal>
		>;
		side?: Side;
		showCloseButton?: boolean;
		children: Snippet;
	} = $props();
</script>

<SheetPortal {...portalProps}>
	<SheetOverlay />
	<SheetPrimitive.Content
		bind:ref
		data-slot="sheet-content"
		data-side={side}
		onInteractOutside={exemptToastsFromDismissal(onInteractOutside)}
		onOpenAutoFocus={focusOnOpen({
			content: () => ref,
			fallback: "library",
			onOpenAutoFocus,
		})}
		class={cn(
			"fixed z-50 flex flex-col bg-popover bg-clip-padding text-sm text-popover-foreground shadow-xl transition duration-200 ease-in-out outline-none data-[side=bottom]:inset-x-0 data-[side=bottom]:bottom-0 data-[side=bottom]:h-auto data-[side=bottom]:border-t data-[side=bottom]:px-safe data-[side=left]:inset-y-0 data-[side=left]:left-0 data-[side=left]:h-full data-[side=left]:w-3/4 data-[side=left]:border-r data-[side=left]:pl-(--safe-area-left) data-[side=right]:inset-y-0 data-[side=right]:right-0 data-[side=right]:h-full data-[side=right]:w-3/4 data-[side=right]:border-l data-[side=right]:pr-(--safe-area-right) data-[side=top]:inset-x-0 data-[side=top]:top-0 data-[side=top]:h-auto data-[side=top]:border-b data-[side=top]:px-safe data-[side=left]:sm:max-w-sm data-[side=right]:sm:max-w-sm data-open:animate-in data-open:fade-in-0 data-[side=bottom]:data-open:slide-in-from-bottom-10 data-[side=left]:data-open:slide-in-from-left-10 data-[side=right]:data-open:slide-in-from-right-10 data-[side=top]:data-open:slide-in-from-top-10 data-closed:animate-out data-closed:fade-out-0 data-[side=bottom]:data-closed:slide-out-to-bottom-10 data-[side=left]:data-closed:slide-out-to-left-10 data-[side=right]:data-closed:slide-out-to-right-10 data-[side=top]:data-closed:slide-out-to-top-10",
			className,
		)}
		{preventOverflowTextSelection}
		{...restProps}
	>
		<ModalPresence />
		{@render children?.()}
		{#if showCloseButton}
			<SheetPrimitive.Close data-slot="sheet-close">
				{#snippet child({ props })}
					<Button
						variant="ghost"
						class="absolute top-4 right-4 bg-secondary"
						size="icon-sm"
						{...props}
					>
						<XIcon />
						<span class="sr-only">{t("common.actions.close")}</span>
					</Button>
				{/snippet}
			</SheetPrimitive.Close>
		{/if}
	</SheetPrimitive.Content>
</SheetPortal>

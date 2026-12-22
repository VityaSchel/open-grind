<script lang="ts">
	import type {
		Command as CommandPrimitive,
		Dialog as DialogPrimitive,
	} from "bits-ui";
	import type { Snippet } from "svelte";

	import * as Dialog from "#lib/components/ui/dialog/index.ts";
	import { t } from "#lib/i18n/index.ts";
	import { dismissOnBackGesture } from "#lib/platform/back-gesture-event.svelte.ts";
	import { cn, type WithoutChildrenOrChild } from "#lib/util/utils.ts";
	import Command from "./command.svelte";

	let {
		open = $bindable(false),
		ref = $bindable(null),
		value = $bindable(""),
		title,
		description,
		showCloseButton,
		portalProps,
		children,
		class: className,
		...restProps
	}: WithoutChildrenOrChild<DialogPrimitive.RootProps> &
		WithoutChildrenOrChild<CommandPrimitive.RootProps> & {
			portalProps?: DialogPrimitive.PortalProps;
			children: Snippet;
			title?: string;
			description?: string;
			showCloseButton?: boolean;
			class?: string;
		} = $props();

	dismissOnBackGesture({ active: () => open, dismiss: () => (open = false) });
</script>

<Dialog.Root bind:open {...restProps}>
	<Dialog.Content
		class={cn(
			"top-1/3 translate-y-0 overflow-hidden rounded-4xl! p-0",
			className,
		)}
		{showCloseButton}
		{portalProps}
	>
		<Dialog.Header class="sr-only">
			<Dialog.Title
				>{title ?? t("common.commandDialog.a11y.title")}</Dialog.Title
			>
			<Dialog.Description
				>{description ??
					t(
						"common.commandDialog.a11y.description",
					)}</Dialog.Description
			>
		</Dialog.Header>
		<Command {...restProps} bind:value bind:ref {children} />
	</Dialog.Content>
</Dialog.Root>

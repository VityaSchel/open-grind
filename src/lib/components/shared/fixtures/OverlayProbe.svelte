<script lang="ts">
	import * as AlertDialog from "#lib/components/ui/alert-dialog/index.ts";
	import * as Command from "#lib/components/ui/command/index.ts";
	import * as ContextMenu from "#lib/components/ui/context-menu/index.ts";
	import * as Dialog from "#lib/components/ui/dialog/index.ts";
	import * as Drawer from "#lib/components/ui/drawer/index.ts";
	import * as DropdownMenu from "#lib/components/ui/dropdown-menu/index.ts";
	import * as Sheet from "#lib/components/ui/sheet/index.ts";
	import MessageContextMenu from "../ContextMenu.svelte";

	let {
		overlay,
		open,
		dismissible,
	}: {
		overlay:
			| "dialog"
			| "alert dialog"
			| "drawer"
			| "sheet"
			| "command palette"
			| "message context menu"
			| "dropdown menu"
			| "inbox context menu";
		open: boolean;
		dismissible?: boolean;
	} = $props();

	const anchor = { getBoundingClientRect: () => new DOMRect(0, 0, 10, 10) };
</script>

{#snippet probe()}
	<span data-slot="overlay-probe"></span>
{/snippet}

{#if overlay === "dialog"}
	<Dialog.Root {open}>
		<Dialog.Content>{@render probe()}</Dialog.Content>
	</Dialog.Root>
{:else if overlay === "alert dialog"}
	<AlertDialog.Root {open} {dismissible}>
		<AlertDialog.Content>{@render probe()}</AlertDialog.Content>
	</AlertDialog.Root>
{:else if overlay === "drawer"}
	<Drawer.Root {open}>
		<Drawer.Content>{@render probe()}</Drawer.Content>
	</Drawer.Root>
{:else if overlay === "sheet"}
	<Sheet.Root {open}>
		<Sheet.Content>{@render probe()}</Sheet.Content>
	</Sheet.Root>
{:else if overlay === "command palette"}
	<Command.Dialog {open}>{@render probe()}</Command.Dialog>
{:else if overlay === "message context menu"}
	{#if open}
		<MessageContextMenu {anchor} onClose={() => {}}>
			{#snippet content()}{@render probe()}{/snippet}
		</MessageContextMenu>
	{/if}
{:else if overlay === "dropdown menu"}
	<DropdownMenu.Root {open}>
		<DropdownMenu.Content>{@render probe()}</DropdownMenu.Content>
	</DropdownMenu.Root>
{:else}
	<ContextMenu.Root {open}>
		<ContextMenu.Content>{@render probe()}</ContextMenu.Content>
	</ContextMenu.Root>
{/if}

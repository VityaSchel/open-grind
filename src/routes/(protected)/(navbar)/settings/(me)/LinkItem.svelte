<script lang="ts">
	import ArrowSquareOutIcon from "phosphor-svelte/lib/ArrowSquareOutIcon";

	import { Button } from "#lib/components/ui/button/index.ts";
	import * as Dialog from "#lib/components/ui/dialog/index.ts";
	import * as Item from "#lib/components/ui/item/index.ts";
	import Link from "#lib/components/ui/link/Link.svelte";
	import { dismissOnBackGesture } from "#lib/platform/back-gesture-event.svelte.ts";
	import ButtonItemContent from "./ButtonItemContent.svelte";

	let {
		label,
		destination,
		icon,
		warning,
		...attributes
	}: {
		label: string;
		destination: string;
		icon: import("svelte").Snippet;
		warning?: {
			title: string;
			description: string;
			primary: { label: string; destination: string };
			secondary: { label: string; destination: string };
		};
	} & import("svelte/elements").HTMLAttributes<HTMLElement> = $props();

	let warningOpen = $state(false);

	dismissOnBackGesture({
		active: () => warningOpen,
		dismiss: () => (warningOpen = false),
	});
</script>

{#snippet content()}
	<Item.Media>
		{@render icon()}
	</Item.Media>
	<Item.Content class="min-w-0">
		<Item.Title class="line-clamp-none text-start whitespace-normal"
			>{label}</Item.Title
		>
	</Item.Content>
	<Item.Actions>
		<ArrowSquareOutIcon class="size-4" />
	</Item.Actions>
{/snippet}
<Item.Root variant="default" size="sm" {...attributes}>
	{#snippet child({ props })}
		{#if warning}
			<ButtonItemContent
				{...props}
				variant="ghost"
				onclick={() => (warningOpen = true)}
			>
				{@render content()}
			</ButtonItemContent>
		{:else}
			<Link
				href={destination}
				{...props}
				class={[props.class, "flex-nowrap!"]}
			>
				{@render content()}
			</Link>
		{/if}
	{/snippet}
</Item.Root>
{#if warning}
	{#snippet warningButton(link: {
		variant: import("svelte").ComponentProps<typeof Button>["variant"];
		destination: string;
		label: string;
	})}
		<Button
			variant={link.variant}
			class="h-auto min-h-9 py-1.5 whitespace-normal"
			href={link.destination}
			target="_blank"
			rel="nofollow noreferrer noopener"
		>
			<span class="inline-block w-full text-center text-balance">
				{link.label}
			</span>
		</Button>
	{/snippet}
	<Dialog.Root bind:open={warningOpen}>
		<Dialog.Content
			class="flex flex-col max-settings-dialog:max-w-[calc(100%-1rem)] max-settings-dialog:text-center"
		>
			<Dialog.Header class="max-w-full">
				<Dialog.Title>{warning.title}</Dialog.Title>
				<Dialog.Description>
					{warning.description}
				</Dialog.Description>
			</Dialog.Header>
			<Dialog.Footer class="max-w-full flex-col sm:flex-col">
				{@render warningButton({
					variant: "default",
					...warning.primary,
				})}
				{@render warningButton({
					variant: "secondary",
					...warning.secondary,
				})}
			</Dialog.Footer>
		</Dialog.Content>
	</Dialog.Root>
{/if}

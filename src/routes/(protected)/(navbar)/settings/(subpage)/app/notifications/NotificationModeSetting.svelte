<script lang="ts">
	import GearIcon from "phosphor-svelte/lib/GearIcon";

	import RadioMark from "#lib/components/shared/RadioMark.svelte";
	import { Badge } from "#lib/components/ui/badge/index.ts";
	import { Button } from "#lib/components/ui/button/index.ts";
	import * as Item from "#lib/components/ui/item/index.ts";
	import { Spinner } from "#lib/components/ui/spinner/index.ts";
	import { type PlainMessageKey, t } from "#lib/i18n/index.ts";
	import {
		openFastModeConfig,
		selectNotificationMode,
	} from "#lib/push/delivery.svelte.ts";
	import { notificationSettings } from "#lib/push/notification-state.svelte.ts";
	import { RovingFocusState } from "#lib/util/roving-focus-state.svelte.ts";
	import { cn } from "#lib/util/utils.ts";
	import type { FastSource, NotificationMode } from "#lib/push/types.ts";
	import FastModeConfigSheet from "./FastModeConfigSheet.svelte";
	import PushAddonAlert from "./PushAddonAlert.svelte";

	const modeKeys = {
		fast: {
			title: "settings.notifications.mode.fast.title",
			description: "settings.notifications.mode.fast.sourcesDescription",
		},
		slow: {
			title: "settings.notifications.mode.slow.title",
			description: "settings.notifications.mode.slow.description",
		},
	} as const satisfies Record<
		NotificationMode,
		Record<"title" | "description", PlainMessageKey>
	>;

	const sourceLabelKeys = {
		addon: "settings.notifications.fastConfig.field.addon",
		relay: "settings.notifications.fastConfig.field.relay",
	} as const satisfies Record<FastSource, PlainMessageKey>;

	const modes: { mode: NotificationMode; recommended: boolean }[] = [
		{ mode: "fast", recommended: true },
		{ mode: "slow", recommended: false },
	];

	const roving = new RovingFocusState({
		keys: () => modes.map(({ mode }) => mode),
		orientation: "vertical",
		wrap: "loop",
		restingKey: () => notificationSettings.mode,
	});

	let configureField = $state<HTMLElement | null>(null);
	let configSheet = $state<ReturnType<typeof FastModeConfigSheet> | null>(
		null,
	);

	const locked = $derived(
		notificationSettings.busy || !notificationSettings.enabled,
	);

	const configureLabel = $derived(
		notificationSettings.fastSource === null
			? "settings.notifications.fastConfig.field.unconfigured"
			: sourceLabelKeys[notificationSettings.fastSource],
	);

	function focusSelectedMode(event: Event): void {
		event.preventDefault();
		void roving.focus({ key: notificationSettings.mode });
	}

	function focusAfterAddonDialog(event: Event): void {
		if (!notificationSettings.configDialogOpen) {
			focusSelectedMode(event);
			return;
		}
		event.preventDefault();
		configSheet?.focusAddonOption();
	}

	function focusConfigureField(event: Event): void {
		event.preventDefault();
		configureField?.focus();
	}
</script>

<div
	role="listbox"
	aria-label={t("settings.notifications.mode.a11y.group")}
	data-disabled={locked ? "" : undefined}
	class="flex w-full flex-col overflow-hidden rounded-2xl border border-border transition-opacity data-disabled:opacity-60"
	{@attach roving.container}
>
	{#each modes as { mode, recommended } (mode)}
		{@const enabling =
			mode === "fast" && notificationSettings.phase === "enablingFast"}
		{@const selected = notificationSettings.mode === mode}
		<button
			type="button"
			role="option"
			aria-selected={selected}
			aria-disabled={locked}
			aria-busy={enabling}
			class={cn(
				Item.itemVariants(),
				"items-start rounded-none border-0 text-left -outline-offset-2 not-first:border-t not-first:border-border first:rounded-t-[inherit] last:rounded-b-[inherit]",
			)}
			onclick={() => {
				if (!locked) void selectNotificationMode(mode);
			}}
			{@attach roving.item(mode)}
		>
			<Item.Content>
				<Item.Title>
					{t(modeKeys[mode].title)}
					{#if recommended}
						<Badge
							variant="secondary"
							class="font-normal text-primary"
						>
							{t("settings.notifications.mode.recommended")}
						</Badge>
					{/if}
				</Item.Title>
				<Item.Description class="line-clamp-none text-wrap">
					{t(modeKeys[mode].description)}
				</Item.Description>
			</Item.Content>
			<Item.Actions class="self-start pt-0.5">
				{#if enabling}
					<Spinner aria-hidden="true" />
				{:else}
					<RadioMark checked={selected} />
				{/if}
			</Item.Actions>
		</button>
		{#if mode === "fast"}
			<div data-slot="fast-mode-config-field" class="px-4 pb-3.5">
				<Button
					bind:ref={configureField}
					variant="secondary"
					size="sm"
					aria-haspopup="dialog"
					disabled={locked}
					onclick={openFastModeConfig}
				>
					<GearIcon weight="fill" aria-hidden="true" />
					{t(configureLabel)}
				</Button>
			</div>
		{/if}
	{/each}
</div>
<FastModeConfigSheet
	bind:this={configSheet}
	onCloseAutoFocus={focusConfigureField}
/>
<PushAddonAlert onCloseAutoFocus={focusAfterAddonDialog} />

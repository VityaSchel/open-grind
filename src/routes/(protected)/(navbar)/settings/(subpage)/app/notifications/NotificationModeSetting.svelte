<script lang="ts">
	import RadioMark from "#lib/components/shared/RadioMark.svelte";
	import { Badge } from "#lib/components/ui/badge/index.ts";
	import * as Item from "#lib/components/ui/item/index.ts";
	import { Spinner } from "#lib/components/ui/spinner/index.ts";
	import { type PlainMessageKey, t } from "#lib/i18n/index.ts";
	import { selectDelivery } from "#lib/push/delivery.svelte.ts";
	import { fastModeOptions } from "#lib/push/index.ts";
	import { notificationSettings } from "#lib/push/notification-state.svelte.ts";
	import { RovingFocusState } from "#lib/util/roving-focus-state.svelte.ts";
	import { cn } from "#lib/util/utils.ts";
	import type { DeliveryOption } from "#lib/push/types.ts";
	import PushAddonAlert from "./PushAddonAlert.svelte";
	import RelayConsentSheet from "./RelayConsentSheet.svelte";

	const descriptionKeys = {
		addon: "settings.notifications.mode.addon.description",
		relay: "settings.notifications.mode.relay.description",
		slow: "settings.notifications.mode.slow.description",
	} as const satisfies Record<DeliveryOption, PlainMessageKey>;

	const options = $derived<DeliveryOption[]>([
		...fastModeOptions().filter((source) =>
			source === "addon"
				? notificationSettings.playServices !== false
				: notificationSettings.pushServer !== null,
		),
		"slow",
	]);

	const titles = $derived<Record<DeliveryOption, string>>({
		addon: t("settings.notifications.mode.addon.title"),
		relay: t("settings.notifications.mode.relay.title", {
			host: notificationSettings.pushServer?.host ?? "",
		}),
		slow: t("settings.notifications.mode.slow.title"),
	});

	const roving = new RovingFocusState({
		keys: () => options,
		orientation: "vertical",
		wrap: "loop",
		restingKey: () => notificationSettings.delivery,
	});

	const locked = $derived(
		notificationSettings.busy || !notificationSettings.enabled,
	);

	function focusSelectedOption(event: Event): void {
		event.preventDefault();
		void roving.focus();
	}
</script>

<div
	role="listbox"
	aria-label={t("settings.notifications.mode.a11y.group")}
	data-disabled={locked ? "" : undefined}
	class="flex w-full flex-col overflow-hidden rounded-2xl border border-border transition-opacity data-disabled:opacity-60"
	{@attach roving.container}
>
	{#each options as option (option)}
		{@const enabling = notificationSettings.enabling === option}
		{@const selected = notificationSettings.delivery === option}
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
				if (!locked) void selectDelivery(option);
			}}
			{@attach roving.item(option)}
		>
			<Item.Content>
				<Item.Title>
					{titles[option]}
					{#if option === "addon"}
						<Badge
							variant="secondary"
							class="font-normal text-primary"
						>
							{t("settings.notifications.mode.recommended")}
						</Badge>
					{/if}
				</Item.Title>
				<Item.Description class="line-clamp-none text-wrap">
					{t(descriptionKeys[option])}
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
	{/each}
</div>
<PushAddonAlert onCloseAutoFocus={focusSelectedOption} />
<RelayConsentSheet onCloseAutoFocus={focusSelectedOption} />

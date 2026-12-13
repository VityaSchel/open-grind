<script lang="ts">
	import RadioMark from "#lib/components/shared/RadioMark.svelte";
	import { Badge } from "#lib/components/ui/badge/index.ts";
	import * as Item from "#lib/components/ui/item/index.ts";
	import { Spinner } from "#lib/components/ui/spinner/index.ts";
	import { type PlainMessageKey, t } from "#lib/i18n/index.ts";
	import { currentPlatform } from "#lib/platform/os.ts";
	import { selectDelivery } from "#lib/push/delivery.svelte.ts";
	import { fastModeOptions } from "#lib/push/index.ts";
	import {
		notificationSettings,
		offersSlowMode,
	} from "#lib/push/notification-state.svelte.ts";
	import { RovingFocusState } from "#lib/util/roving-focus-state.svelte.ts";
	import { cn } from "#lib/util/utils.ts";
	import type { DeliveryOption } from "#lib/push/types.ts";
	import PushAddonAlert from "./PushAddonAlert.svelte";
	import RelayConsentSheet from "./RelayConsentSheet.svelte";

	const host = $derived(notificationSettings.pushServer?.host ?? "");
	const selfHosted = $derived(
		notificationSettings.pushServer?.official === false,
	);

	const platformCopy = $derived.by(
		(): {
			relayTitle: string;
			relayDescription: PlainMessageKey | null;
		} => {
			switch (currentPlatform()) {
				case "ios":
					return {
						relayTitle: host,
						relayDescription: selfHosted
							? null
							: "settings.notifications.mode.relay.apple.description",
					};
				case "android":
				case "linux":
				case "macos":
				case "windows":
					return {
						relayTitle: t(
							"settings.notifications.mode.relay.title",
							{ host },
						),
						relayDescription: selfHosted
							? "settings.notifications.mode.relay.selfHostedDescription"
							: "settings.notifications.mode.relay.description",
					};
			}
		},
	);

	const descriptionKeys = $derived({
		addon: "settings.notifications.mode.addon.description",
		relay: platformCopy.relayDescription,
		slow: "settings.notifications.mode.slow.description",
	} as const satisfies Record<DeliveryOption, PlainMessageKey | null>);

	const options = $derived<DeliveryOption[]>([
		...fastModeOptions().filter((source) =>
			source === "addon"
				? notificationSettings.playServices !== false
				: notificationSettings.pushServer !== null,
		),
		...(offersSlowMode() ? (["slow"] as const) : []),
	]);

	const recommended = $derived<DeliveryOption | undefined>(
		options.length > 1
			? options.find((option) => option !== "slow")
			: undefined,
	);

	const titles = $derived<Record<DeliveryOption, string>>({
		addon: t("settings.notifications.mode.addon.title"),
		relay: platformCopy.relayTitle,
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
		{@const descriptionKey = descriptionKeys[option]}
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
					{#if option === recommended}
						<Badge
							variant="secondary"
							class="font-normal text-primary"
						>
							{t("settings.notifications.mode.recommended")}
						</Badge>
					{/if}
				</Item.Title>
				{#if descriptionKey !== null}
					<Item.Description class="line-clamp-none text-wrap">
						{t(descriptionKey)}
					</Item.Description>
				{/if}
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

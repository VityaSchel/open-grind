<script lang="ts">
	import { goto } from "$app/navigation";

	import { showErrorToast } from "#lib/api/error-toast.ts";
	import { setPreferences } from "#lib/app-data/preferences.svelte.ts";
	import PageTitle from "#lib/components/shared/PageTitle.svelte";
	import { Button } from "#lib/components/ui/button/index.ts";
	import { Checkbox } from "#lib/components/ui/checkbox/index.ts";
	import { Label } from "#lib/components/ui/label/index.ts";
	import { t } from "#lib/i18n/index.ts";
	import {
		desktopEntryAvailable,
		desktopEntryInstalled,
		setDesktopEntryInstalled,
	} from "#lib/platform/desktop-entry.svelte.ts";
	import { updatesSelfManaged } from "#lib/updates/capability.svelte.ts";
	import { saveAutomaticChecks } from "#lib/updates/update-settings.svelte.ts";
	import { bottomChrome } from "#lib/util/screen-chrome.svelte.ts";
	import icon from "../../../contrib/logo/open-grind.svg";

	let checkAutomatically = $state(true);
	let addToAppsMenu = $state(true);
	let starting = $state(false);

	const offerAppsMenu = () =>
		desktopEntryAvailable() && !desktopEntryInstalled();

	async function start() {
		starting = true;
		try {
			if (updatesSelfManaged()) {
				await saveAutomaticChecks(checkAutomatically);
			}
			if (addToAppsMenu && offerAppsMenu()) {
				await setDesktopEntryInstalled(true).catch((error: unknown) =>
					showErrorToast({
						label: t("common.desktopEntry.errors.addFailed"),
						error,
					}),
				);
			}
			await setPreferences({ onboardingComplete: true });
			await goto("/");
		} catch (error) {
			starting = false;
			showErrorToast({
				label: t("shell.onboarding.errors.finishSetupFailed"),
				error,
			});
		}
	}
</script>

<PageTitle page={t("shell.onboarding.title")} />

<main
	class="flex min-h-dvh flex-col pt-[calc(2rem+var(--safe-area-top))] px-safe-8"
>
	<div
		class="flex flex-1 flex-col items-center justify-center gap-6 text-center"
	>
		<img src={icon} alt="" class="size-28" />
		<div class="flex flex-col gap-1">
			<h1
				class="font-heading text-3xl font-semibold tracking-tight"
				translate="no"
			>
				Open Grind
			</h1>
			<p class="text-xl text-muted-foreground">
				{t("shell.onboarding.tagline")}
			</p>
		</div>
		<p class="max-w-sm text-balance text-muted-foreground">
			{t("shell.onboarding.description")}
		</p>
	</div>

	<div
		class="sticky bottom-0 flex shrink-0 flex-col items-center gap-2 bg-background pt-2 pb-[calc(2rem+var(--safe-area-bottom))]"
		{@attach bottomChrome}
	>
		{#if updatesSelfManaged() || offerAppsMenu()}
			<div class="flex flex-col items-start pb-1">
				{#if updatesSelfManaged()}
					<Label
						class="flex items-center rounded-xl p-2 leading-snug"
					>
						<Checkbox bind:checked={checkAutomatically} />
						{t("common.updates.checkAutomatically")}
					</Label>
				{/if}
				{#if offerAppsMenu()}
					<Label
						class="flex items-center rounded-xl p-2 leading-snug"
					>
						<Checkbox bind:checked={addToAppsMenu} />
						{t("shell.onboarding.addToAppsMenu")}
					</Label>
				{/if}
			</div>
		{/if}
		<Button
			size="lg"
			class="w-full max-w-100"
			disabled={starting}
			onclick={start}
		>
			{t("shell.onboarding.start")}
		</Button>
	</div>
</main>

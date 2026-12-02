<script lang="ts">
	import { t } from "#lib/i18n/index.ts";
	import { currentPlatform } from "#lib/platform/os.ts";
	import { type HelperState, helperState } from "#lib/push/helper.ts";
	import { pushAvailableHere } from "#lib/push/index.ts";
	import { offersDeliveryModes } from "#lib/push/notification-state.svelte.ts";
	import HelperFastModeSetting from "./HelperFastModeSetting.svelte";
	import NotificationCategoriesSetting from "./NotificationCategoriesSetting.svelte";
	import NotificationMasterSetting from "./NotificationMasterSetting.svelte";
	import NotificationModeSetting from "./NotificationModeSetting.svelte";

	const helperStateHere = $derived.by((): Promise<HelperState> => {
		switch (currentPlatform()) {
			case "ios":
				return helperState().catch(() => "notApplicable");
			case "android":
			case "linux":
			case "macos":
			case "windows":
				return Promise.resolve("notApplicable");
		}
	});
</script>

{#if pushAvailableHere()}
	<NotificationMasterSetting />
	{#if offersDeliveryModes()}
		<NotificationModeSetting />
	{/if}
	<NotificationCategoriesSetting />
{:else}
	{#await helperStateHere then stateHere}
		{#if stateHere === "notApplicable"}
			<p
				class="fixed inset-y-0 inset-x-safe-4 m-auto size-fit text-center text-sm text-balance text-muted-foreground"
			>
				{t("settings.notifications.unsupported")}
			</p>
		{:else}
			<HelperFastModeSetting initialState={stateHere} />
		{/if}
	{/await}
{/if}

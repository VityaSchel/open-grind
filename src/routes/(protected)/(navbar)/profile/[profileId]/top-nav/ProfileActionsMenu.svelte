<script lang="ts">
	import EyeSlashIcon from "phosphor-svelte/lib/EyeSlashIcon";
	import FlagIcon from "phosphor-svelte/lib/FlagIcon";
	import ProhibitIcon from "phosphor-svelte/lib/ProhibitIcon";

	import { blockUser } from "#lib/api/browse/blocks.ts";
	import { hideUser } from "#lib/api/browse/hides.ts";
	import { showBlockFailure } from "#lib/components/report/block-failure.ts";
	import ReportSheet from "#lib/components/report/ReportSheet.svelte";
	import * as DropdownMenu from "#lib/components/ui/dropdown-menu/index.ts";
	import { t } from "#lib/i18n/index.ts";
	import {
		applyViewabilityChange,
		type PendingViewabilityChange,
	} from "../profile-state.svelte";
	import ProfileMenu from "./ProfileMenu.svelte";

	let {
		profileId,
		changingViewability,
		markBlocked,
		markHidden,
	}: {
		profileId: number;
		changingViewability: boolean;
		markBlocked: () => PendingViewabilityChange;
		markHidden: () => PendingViewabilityChange;
	} = $props();

	let reportOpen = $state(false);

	function block() {
		void applyViewabilityChange({
			change: markBlocked,
			request: () => blockUser({ profileId }),
			showFailure: showBlockFailure,
		});
	}
</script>

<ProfileMenu {profileId} disabled={changingViewability}>
	<DropdownMenu.Item onSelect={() => (reportOpen = true)}>
		<FlagIcon class="size-5" />
		{t("profile.topNav.actionsMenu.report")}
	</DropdownMenu.Item>
	<DropdownMenu.Item
		onSelect={() =>
			applyViewabilityChange({
				change: markHidden,
				request: () => hideUser({ profileId }),
				failureLabel: t("common.viewability.errors.hideFailed"),
			})}
	>
		<EyeSlashIcon class="size-5" />
		{t("profile.topNav.actionsMenu.hide")}
	</DropdownMenu.Item>
	<DropdownMenu.Item onSelect={block}>
		<ProhibitIcon class="size-5" />
		{t("profile.topNav.actionsMenu.block")}
	</DropdownMenu.Item>
</ProfileMenu>

<ReportSheet
	bind:open={reportOpen}
	target={{ kind: "profile", profileId }}
	onBlock={block}
/>

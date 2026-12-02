<script lang="ts">
	import CopyIcon from "phosphor-svelte/lib/CopyIcon";
	import DotsThreeIcon from "phosphor-svelte/lib/DotsThreeIcon";
	import EyeSlashIcon from "phosphor-svelte/lib/EyeSlashIcon";
	import FlagIcon from "phosphor-svelte/lib/FlagIcon";
	import ProhibitIcon from "phosphor-svelte/lib/ProhibitIcon";
	import { toast } from "svelte-sonner";

	import { blockUser } from "#lib/api/browse/blocks.ts";
	import { hideUser } from "#lib/api/browse/hides.ts";
	import { showErrorToast } from "#lib/api/error-toast.ts";
	import { showBlockFailure } from "#lib/components/report/block-failure.ts";
	import ReportSheet from "#lib/components/report/ReportSheet.svelte";
	import { Button } from "#lib/components/ui/button/index.ts";
	import * as DropdownMenu from "#lib/components/ui/dropdown-menu/index.ts";
	import { t } from "#lib/i18n/index.ts";
	import {
		applyViewabilityChange,
		type PendingViewabilityChange,
	} from "../profile-state.svelte";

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

<DropdownMenu.Root>
	<DropdownMenu.Trigger disabled={changingViewability}>
		{#snippet child({ props: { class: className, ...props } })}
			<Button
				size="icon-lg"
				variant="secondary"
				aria-label={t("profile.topNav.actionsMenu.a11y.trigger")}
				class={[className, "size-12"]}
				{...props}
			>
				<DotsThreeIcon class="size-8" />
			</Button>
		{/snippet}
	</DropdownMenu.Trigger>
	<DropdownMenu.Content class="w-42" align="end">
		<DropdownMenu.Item
			onSelect={async () => {
				try {
					const clipboard =
						await import("@tauri-apps/plugin-clipboard-manager");
					await clipboard.writeText(String(profileId));
					toast.success(
						t("profile.topNav.actionsMenu.idCopied", {
							id: String(profileId),
						}),
					);
				} catch (error) {
					console.error(error);
					showErrorToast({
						label: t(
							"profile.topNav.actionsMenu.errors.copyIdFailed",
						),
						error,
					});
				}
			}}
		>
			<CopyIcon class="size-5" />
			{t("profile.topNav.actionsMenu.copyId")}
		</DropdownMenu.Item>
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
	</DropdownMenu.Content>
</DropdownMenu.Root>

<ReportSheet
	bind:open={reportOpen}
	target={{ kind: "profile", profileId }}
	onBlock={block}
/>

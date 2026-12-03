<script lang="ts">
	import CopyIcon from "phosphor-svelte/lib/CopyIcon";
	import DotsThreeIcon from "phosphor-svelte/lib/DotsThreeIcon";
	import { toast } from "svelte-sonner";
	import type { Snippet } from "svelte";

	import { showErrorToast } from "#lib/api/error-toast.ts";
	import { Button } from "#lib/components/ui/button/index.ts";
	import * as DropdownMenu from "#lib/components/ui/dropdown-menu/index.ts";
	import { t } from "#lib/i18n/index.ts";

	let {
		profileId,
		disabled,
		children,
	}: { profileId: number; disabled?: boolean; children?: Snippet } = $props();

	async function copyProfileId() {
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
				label: t("profile.topNav.actionsMenu.errors.copyIdFailed"),
				error,
			});
		}
	}
</script>

<DropdownMenu.Root>
	<DropdownMenu.Trigger {disabled}>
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
		<DropdownMenu.Item onSelect={copyProfileId}>
			<CopyIcon class="size-5" />
			{t("profile.topNav.actionsMenu.copyId")}
		</DropdownMenu.Item>
		{@render children?.()}
	</DropdownMenu.Content>
</DropdownMenu.Root>

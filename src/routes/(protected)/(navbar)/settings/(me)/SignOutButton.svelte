<script lang="ts">
	import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
	import SignOutIcon from "phosphor-svelte/lib/SignOutIcon";

	import { signOut } from "#lib/api/sign-out.ts";
	import * as AlertDialog from "#lib/components/ui/alert-dialog/index.ts";
	import * as Item from "#lib/components/ui/item/index.ts";
	import { Spinner } from "#lib/components/ui/spinner/index.ts";
	import { t } from "#lib/i18n/index.ts";
	import ButtonItemContent from "./ButtonItemContent.svelte";

	let attributes: import("svelte/elements").HTMLAttributes<HTMLElement> =
		$props();

	let alertOpen = $state(false);
	let signingOut = $state(false);

	async function confirmSignOut() {
		signingOut = true;
		try {
			await signOut();
		} finally {
			signingOut = false;
			alertOpen = false;
		}
	}
</script>

<Item.Root variant="outline" {...attributes}>
	{#snippet child({ props })}
		<ButtonItemContent
			{...props}
			variant="outline"
			onclick={() => (alertOpen = true)}
		>
			<Item.Media>
				<SignOutIcon weight="fill" class="size-5" />
			</Item.Media>
			<Item.Content class="min-w-0">
				<Item.Title
					class="inline-block w-full min-w-0 truncate text-left"
				>
					{t("common.actions.signOut")}
				</Item.Title>
			</Item.Content>
			<Item.Actions>
				<CaretRightIcon class="size-4" />
			</Item.Actions>
		</ButtonItemContent>
	{/snippet}
</Item.Root>
<AlertDialog.Root bind:open={alertOpen} dismissible={!signingOut}>
	<AlertDialog.Content>
		<AlertDialog.Header>
			<AlertDialog.Title
				>{t("settings.me.signOut.title")}</AlertDialog.Title
			>
			<AlertDialog.Description>
				{t("settings.me.signOut.description")}
			</AlertDialog.Description>
		</AlertDialog.Header>
		<AlertDialog.Footer>
			<fieldset disabled={signingOut} class="contents">
				<AlertDialog.Cancel size="lg" data-autofocus>
					{t("common.actions.cancel")}
				</AlertDialog.Cancel>
				<AlertDialog.Action
					onclick={() => void confirmSignOut()}
					size="lg"
					aria-busy={signingOut}
				>
					{#if signingOut}
						<Spinner aria-hidden="true" />
					{/if}
					{t("common.actions.continue")}
				</AlertDialog.Action>
			</fieldset>
		</AlertDialog.Footer>
	</AlertDialog.Content>
</AlertDialog.Root>

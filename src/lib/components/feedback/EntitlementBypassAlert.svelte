<script lang="ts">
	import * as AlertDialog from "#lib/components/ui/alert-dialog/index.ts";
	import Link from "#lib/components/ui/link/Link.svelte";
	import { Spinner } from "#lib/components/ui/spinner/index.ts";
	import {
		dismissEntitlementBypass,
		entitlementBypassState,
		runEntitlementBypass,
	} from "#lib/entitlements/bypass.svelte.ts";
	import { t } from "#lib/i18n/index.ts";
	import Rich from "#lib/i18n/Rich.svelte";
</script>

<AlertDialog.Root
	bind:open={
		() => entitlementBypassState.open,
		(next) => {
			if (!next) dismissEntitlementBypass();
		}
	}
	dismissible={!entitlementBypassState.busy}
>
	<AlertDialog.Content>
		<AlertDialog.Header>
			<AlertDialog.Title
				>{t("feedback.entitlementBypass.title")}</AlertDialog.Title
			>
			<AlertDialog.Description>
				<p class="mb-3">
					{entitlementBypassState.reason === null
						? ""
						: t(entitlementBypassState.reason)}
				</p>
				<Rich key="feedback.entitlementBypass.explanation">
					{#snippet bypassGuideLink(text)}<Link
							href="https://opengrind.org/guides/bypasses"
							>{text}</Link
						>{/snippet}
				</Rich>
			</AlertDialog.Description>
		</AlertDialog.Header>
		<AlertDialog.Footer>
			<fieldset disabled={entitlementBypassState.busy} class="contents">
				<AlertDialog.Cancel size="lg" data-autofocus="keyboard"
					>{t("common.actions.cancel")}</AlertDialog.Cancel
				>
				<AlertDialog.Action
					size="lg"
					onclick={() => void runEntitlementBypass()}
					aria-busy={entitlementBypassState.busy}
				>
					{#if entitlementBypassState.busy}
						<Spinner aria-hidden="true" />
					{/if}
					{t("feedback.entitlementBypass.bypass")}
				</AlertDialog.Action>
			</fieldset>
		</AlertDialog.Footer>
	</AlertDialog.Content>
</AlertDialog.Root>

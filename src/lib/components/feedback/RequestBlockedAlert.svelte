<script lang="ts">
	import { toast } from "svelte-sonner";

	import { callMethod } from "#lib/api/methods.ts";
	import {
		requestBlockedAlertState,
		type RequestBlockKind,
	} from "#lib/api/request-blocked-state.svelte.ts";
	import * as AlertDialog from "#lib/components/ui/alert-dialog/index.ts";
	import { Checkbox } from "#lib/components/ui/checkbox/index.ts";
	import { Label } from "#lib/components/ui/label/index.ts";
	import Link from "#lib/components/ui/link/Link.svelte";
	import { Spinner } from "#lib/components/ui/spinner/index.ts";
	import { type MessageKey, t } from "#lib/i18n/index.ts";
	import Rich from "#lib/i18n/Rich.svelte";
	import { dismissOnBackGesture } from "#lib/platform/back-gesture-event.svelte.ts";

	const copyKeys = {
		cloudflare: {
			title: "feedback.requestBlocked.cloudflare.title",
			description: "feedback.requestBlocked.cloudflare.description",
			advice: "feedback.requestBlocked.cloudflare.advice",
		},
		network: {
			title: "feedback.requestBlocked.network.title",
			description: "feedback.requestBlocked.network.description",
			advice: "feedback.requestBlocked.network.advice",
		},
	} as const satisfies Record<
		RequestBlockKind,
		Record<"title" | "description" | "advice", MessageKey>
	>;

	let submitting = $state(false);

	const escapeKeydownBehavior = $derived(submitting ? "ignore" : "close");

	dismissOnBackGesture({
		active: () => requestBlockedAlertState.open,
		dismiss: () => {
			if (!submitting) requestBlockedAlertState.open = false;
		},
	});

	const cloudflare = $derived(requestBlockedAlertState.kind === "cloudflare");

	const copy = $derived(copyKeys[requestBlockedAlertState.kind]);

	async function rotateParameters() {
		submitting = true;
		try {
			await callMethod("rotate_api_params");
			toast.success(t("feedback.requestBlocked.rotated"), {
				id: "rotate-api-params-success",
			});
		} catch (error) {
			console.error(error);
		} finally {
			submitting = false;
			requestBlockedAlertState.open = false;
		}
	}
</script>

<AlertDialog.Root bind:open={requestBlockedAlertState.open}>
	<AlertDialog.Content {escapeKeydownBehavior}>
		<AlertDialog.Header>
			<AlertDialog.Title>{t(copy.title)}</AlertDialog.Title>
			<AlertDialog.Description>
				{t(copy.description)}
				{#if cloudflare}
					<Rich key="feedback.requestBlocked.cloudflare.knownIssue">
						{#snippet knownIssueLink(text)}<Link
								href="https://git.opengrind.org/open-grind/open-grind/issues/81"
								>{text}</Link
							>{/snippet}
					</Rich>
				{/if}
				<span class="font-semibold"
					>{t("feedback.requestBlocked.vpnHint")}</span
				>
				{t(copy.advice)}
				<div class="mt-4 flex items-center gap-3 text-left">
					<Checkbox
						id="disable-request-blocked-alert"
						bind:checked={requestBlockedAlertState.disable}
					/>
					<Label
						for="disable-request-blocked-alert"
						class="leading-[calc(1.25rem*var(--text-scale,1))]"
					>
						{t("feedback.requestBlocked.dontShowAgain")}</Label
					>
				</div>
			</AlertDialog.Description>
		</AlertDialog.Header>
		<AlertDialog.Footer>
			<fieldset disabled={submitting} class="contents">
				<AlertDialog.Cancel data-autofocus="keyboard"
					>{t("common.actions.close")}</AlertDialog.Cancel
				>
				<AlertDialog.Action
					onclick={rotateParameters}
					aria-busy={submitting}
				>
					{#if submitting}
						<Spinner aria-hidden="true" />
					{/if}
					{t("feedback.requestBlocked.rotate")}
				</AlertDialog.Action>
			</fieldset>
		</AlertDialog.Footer>
	</AlertDialog.Content>
</AlertDialog.Root>

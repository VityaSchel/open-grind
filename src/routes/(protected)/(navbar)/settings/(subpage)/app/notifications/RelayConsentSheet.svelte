<script lang="ts">
	import type { Attachment } from "svelte/attachments";

	import { anchorToastsAbove } from "#lib/components/feedback/toast-anchor.ts";
	import { Button } from "#lib/components/ui/button/index.ts";
	import Link from "#lib/components/ui/link/Link.svelte";
	import * as ResponsiveDialog from "#lib/components/ui/responsive-dialog/index.ts";
	import { Spinner } from "#lib/components/ui/spinner/index.ts";
	import { t } from "#lib/i18n/index.ts";
	import {
		agreeToRelay,
		dismissRelayConsent,
	} from "#lib/push/delivery.svelte.ts";
	import { notificationSettings } from "#lib/push/notification-state.svelte.ts";

	let { onCloseAutoFocus }: { onCloseAutoFocus: (event: Event) => void } =
		$props();

	const LEARN_MORE_URL = "https://opengrind.org/guides/push-service";
	const TOAST_GAP_PX = 12;

	const busy = $derived(notificationSettings.enabling === "relay");

	const anchorToastsToDrawer: Attachment<HTMLElement> = (node) => {
		const drawer = node.closest<HTMLElement>(
			'[data-slot="drawer-content"]',
		);
		if (drawer === null) return;
		return anchorToastsAbove(() => surfaceTop(drawer) - TOAST_GAP_PX);
	};

	function surfaceTop(drawer: HTMLElement): number {
		const inset = Number.parseFloat(
			getComputedStyle(drawer, "::before").top,
		);
		return (
			drawer.getBoundingClientRect().top +
			(Number.isNaN(inset) ? 0 : inset)
		);
	}
</script>

<ResponsiveDialog.Root
	bind:open={
		() => notificationSettings.relayConsentOpen,
		(next) => {
			if (!next) dismissRelayConsent();
		}
	}
	dismissible={!busy}
>
	<ResponsiveDialog.Content
		drawerClass="mx-auto max-w-160"
		dialogClass="sm:max-w-md"
		{onCloseAutoFocus}
	>
		<ResponsiveDialog.Header>
			<ResponsiveDialog.Title>
				{t("settings.notifications.consent.title")}
			</ResponsiveDialog.Title>
			<ResponsiveDialog.Description class="text-wrap">
				{t("settings.notifications.consent.body")}
			</ResponsiveDialog.Description>
			<p
				data-slot="relay-consent-links"
				class="text-sm text-muted-foreground"
				{@attach anchorToastsToDrawer}
			>
				<Link
					href={LEARN_MORE_URL}
					class="font-medium text-primary underline underline-offset-2"
				>
					{t("common.actions.learnMore")}
				</Link>
				<span aria-hidden="true">·</span>
				<Link
					href={notificationSettings.pushServer?.privacyPolicy}
					class="font-medium text-primary underline underline-offset-2"
				>
					{t("settings.notifications.consent.privacyPolicy")}
				</Link>
			</p>
		</ResponsiveDialog.Header>
		<ResponsiveDialog.Footer drawerClass="flex-col-reverse">
			<fieldset disabled={busy} class="contents">
				<Button
					variant="outline"
					size="lg"
					onclick={dismissRelayConsent}
				>
					{t("common.actions.cancel")}
				</Button>
				<Button
					size="lg"
					aria-busy={busy}
					onclick={() => void agreeToRelay()}
				>
					{#if busy}
						<Spinner aria-hidden="true" />
					{/if}
					{t("settings.notifications.consent.agree")}
				</Button>
			</fieldset>
		</ResponsiveDialog.Footer>
	</ResponsiveDialog.Content>
</ResponsiveDialog.Root>

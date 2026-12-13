<script lang="ts">
	import type { Attachment } from "svelte/attachments";

	import { anchorToastsAbove } from "#lib/components/feedback/toast-anchor.ts";
	import { Button } from "#lib/components/ui/button/index.ts";
	import Link from "#lib/components/ui/link/Link.svelte";
	import * as ResponsiveDialog from "#lib/components/ui/responsive-dialog/index.ts";
	import { Spinner } from "#lib/components/ui/spinner/index.ts";
	import { type PlainMessageKey, t } from "#lib/i18n/index.ts";
	import { currentPlatform } from "#lib/platform/os.ts";
	import {
		agreeToRelay,
		dismissRelayConsent,
	} from "#lib/push/delivery.svelte.ts";
	import { notificationSettings } from "#lib/push/notification-state.svelte.ts";
	import type { RelaySetupStage } from "#lib/push/types.ts";

	let { onCloseAutoFocus }: { onCloseAutoFocus: (event: Event) => void } =
		$props();

	const LEARN_MORE_URL = "https://opengrind.org/guides/push-service";
	const TOAST_GAP_PX = 12;

	const progressKeys = {
		"checking-server":
			"settings.notifications.consent.progress.checkingServer",
		"waiting-for-distributor":
			"settings.notifications.consent.progress.waitingForDistributor",
		"sending-proof": "settings.notifications.consent.progress.sendingProof",
		"waiting-for-proof":
			"settings.notifications.consent.progress.waitingForProof",
		"waiting-for-token":
			"settings.notifications.consent.progress.waitingForToken",
	} as const satisfies Record<RelaySetupStage, PlainMessageKey>;

	const busy = $derived(notificationSettings.enabling === "relay");
	const stage = $derived(busy ? notificationSettings.relaySetupStage : null);
	const privacyPolicy = $derived(
		notificationSettings.pushServer?.privacyPolicy ?? null,
	);
	const selfHostedHost = $derived(
		notificationSettings.pushServer?.official === false
			? notificationSettings.pushServer.host
			: null,
	);

	const body = $derived.by((): string => {
		const host = selfHostedHost;
		switch (currentPlatform()) {
			case "ios":
				return host === null
					? t("settings.notifications.consent.apple.body")
					: t("settings.notifications.consent.apple.selfHostedBody", {
							host,
						});
			case "android":
			case "linux":
			case "macos":
			case "windows":
				return host === null
					? t("settings.notifications.consent.body")
					: t("settings.notifications.consent.selfHostedBody", {
							host,
						});
		}
	});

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
				{body}
			</ResponsiveDialog.Description>
			{#if privacyPolicy !== null}
				<p
					data-slot="relay-consent-links"
					class="text-sm text-muted-foreground"
				>
					<Link
						href={LEARN_MORE_URL}
						class="font-medium text-primary underline underline-offset-2"
					>
						{t("common.actions.learnMore")}
					</Link>
					<span aria-hidden="true">·</span>
					<Link
						href={privacyPolicy}
						class="font-medium text-primary underline underline-offset-2"
					>
						{t("settings.notifications.consent.privacyPolicy")}
					</Link>
				</p>
			{/if}
		</ResponsiveDialog.Header>
		<ResponsiveDialog.Footer
			drawerClass="flex-col-reverse"
			dialogClass="sm:items-start"
		>
			<Button variant="outline" size="lg" onclick={dismissRelayConsent}>
				{t("common.actions.cancel")}
			</Button>
			<div class="flex flex-col">
				<Button
					size="lg"
					disabled={busy}
					aria-busy={busy}
					onclick={() => void agreeToRelay()}
				>
					{#if busy}
						<Spinner aria-hidden="true" />
					{/if}
					{t("settings.notifications.consent.agree")}
				</Button>
				<p
					data-slot="relay-consent-progress"
					aria-live="polite"
					class="w-0 min-w-full text-center text-sm text-muted-foreground"
					{@attach anchorToastsToDrawer}
				>
					{#if stage !== null}
						<span class="block pt-2">{t(progressKeys[stage])}</span>
					{/if}
				</p>
			</div>
		</ResponsiveDialog.Footer>
	</ResponsiveDialog.Content>
</ResponsiveDialog.Root>

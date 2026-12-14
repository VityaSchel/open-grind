<script lang="ts">
	import "@fontsource-variable/ibm-plex-sans/wght.css";
	import "@fontsource-variable/ibm-plex-sans/wght-italic.css";

	import "../layout.css";
	import { beforeNavigate } from "$app/navigation";
	import IconContext from "phosphor-svelte/lib/IconContext";
	import { onMount, untrack } from "svelte";
	import { Toaster } from "svelte-sonner";

	import { appLifecycle } from "#lib/api/app-lifecycle.svelte.ts";
	import { startGoogleHandoffWatch } from "#lib/api/google-handoff.ts";
	import { startHiddenAccountWatch } from "#lib/api/sign-out.ts";
	import {
		hydratePreferences,
		preferencesLoaded,
		preferencesSnapshot,
	} from "#lib/app-data/preferences.svelte.ts";
	import { abortBackdropBlurTrialGesture } from "#lib/blur/calibration/trial.svelte.ts";
	import { hydrateBackdropCompositing } from "#lib/blur/compositing.svelte.ts";
	import { applyBackdropBlurQuality } from "#lib/blur/quality.svelte.ts";
	import { t } from "#lib/i18n/index.ts";
	import { blockNativeMenu } from "#lib/platform/block-native-menu.ts";
	import { blockZoom } from "#lib/platform/block-zoom.ts";
	import { bindContextMenuKey } from "#lib/platform/context-menu-key.ts";
	import { trackHoverPointer } from "#lib/platform/hover-pointer.ts";
	import { keepLinksInApp } from "#lib/platform/in-app-links.ts";
	import {
		installNativeInsets,
		type NativeInsets,
	} from "#lib/platform/native-insets.ts";
	import { scrollPageFromKeys } from "#lib/platform/page-scroll-keys.ts";
	import { returnFocusAfterBusy } from "#lib/platform/return-focus-after-busy.ts";
	import { revealKeyboardFocus } from "#lib/platform/reveal-keyboard-focus.ts";
	import { installScreenReaderWatch } from "#lib/platform/screen-reader.svelte.ts";
	import { installScrollGestureBridge } from "#lib/platform/scroll-gesture.ts";
	import { applySoftKeyboardLayout } from "#lib/platform/soft-keyboard.svelte.ts";
	import { installSystemBack } from "#lib/platform/system-back-gesture.svelte.ts";
	import { followSystemTextSize } from "#lib/platform/system-text-size.ts";
	import { watchHelperNotices } from "#lib/push/helper-notices.ts";
	import { reconcileNotifications } from "#lib/push/notifications.svelte.ts";
	import { startPushWatch } from "#lib/push/watch.ts";
	import { startAddonUpdateWatch } from "#lib/updates/addon.svelte.ts";
	import { updatesSelfManaged } from "#lib/updates/capability.svelte.ts";
	import { startUpdateWatch } from "#lib/updates/updates-manager.ts";
	import { recordHistory } from "#lib/util/history-log.svelte.ts";
	import {
		bottomBlurBarClearance,
		bottomChromeClearance,
		screenChromeCovered,
		topBlurBarClearance,
		topChromeClearance,
	} from "#lib/util/screen-chrome.svelte.ts";

	onMount(() => {
		installScrollGestureBridge();
		installNativeInsets({
			fallback: PUBLIC_TEST_INSETS ? TEST_INSETS : undefined,
		});
		const releaseZoomBlock = blockZoom();
		const releaseNativeMenuBlock = blockNativeMenu();
		const releaseHoverPointer = trackHoverPointer();
		const releaseContextMenuKey = bindContextMenuKey();
		const releaseInAppLinks = keepLinksInApp();
		const releaseKeyboardFocusReveal = revealKeyboardFocus();
		const releaseFocusReturn = returnFocusAfterBusy();
		const releasePageScrollKeys = scrollPageFromKeys();
		const releaseTextSize = followSystemTextSize();
		const releaseHelperNotices = watchHelperNotices();
		const hiddenAccountWatch = startHiddenAccountWatch();
		installSystemBack();
		installScreenReaderWatch();
		void hydratePreferences().catch((error: unknown) => {
			console.error("Failed to hydrate preferences", error);
		});
		void hydrateBackdropCompositing().catch((error: unknown) => {
			console.error("Failed to read backdrop compositing", error);
		});
		return () => {
			releaseZoomBlock();
			releaseNativeMenuBlock();
			releaseHoverPointer();
			releaseContextMenuKey();
			releaseInAppLinks();
			releaseKeyboardFocusReveal();
			releaseFocusReturn();
			releasePageScrollKeys();
			releaseTextSize();
			releaseHelperNotices();
			void hiddenAccountWatch.then((stop) => stop());
		};
	});

	import { PUBLIC_TEST_INSETS } from "$app/env/public";

	import faviconPng from "#lib/assets/favicon.png";
	import AccountStatusAlert from "#lib/components/feedback/AccountStatusAlert.svelte";
	import CopyErrorConfirmAlert from "#lib/components/feedback/CopyErrorConfirmAlert.svelte";
	import EntitlementBypassAlert from "#lib/components/feedback/EntitlementBypassAlert.svelte";
	import GoogleHandoffConfirmAlert from "#lib/components/feedback/GoogleHandoffConfirmAlert.svelte";
	import RequestBlockedAlert from "#lib/components/feedback/RequestBlockedAlert.svelte";
	import SessionErrorAlert from "#lib/components/feedback/SessionErrorAlert.svelte";
	import BackdropBlurFilters from "#lib/components/shared/BackdropBlurFilters.svelte";
	import faviconSvg from "../../contrib/logo/open-grind.svg";

	let { children }: { children?: import("svelte").Snippet } = $props();

	const TEST_INSETS: NativeInsets = {
		top: 64,
		bottom: 64,
		left: 0,
		right: 0,
		ime: false,
	};

	const onboarded = $derived(
		preferencesLoaded() && preferencesSnapshot().onboardingComplete,
	);

	recordHistory();

	beforeNavigate(() => abortBackdropBlurTrialGesture());

	$effect(() => {
		applyBackdropBlurQuality();
	});

	$effect(() => {
		applySoftKeyboardLayout();
	});

	$effect(() => {
		if (!onboarded) return;
		const appUpdates = updatesSelfManaged()
			? startUpdateWatch()
			: Promise.resolve();
		void appUpdates.finally(() => startAddonUpdateWatch());
	});

	$effect(() => {
		if (!onboarded) return;
		untrack(() => {
			void startPushWatch().catch((error: unknown) => {
				console.error("Failed to watch push notifications", error);
			});
		});
	});

	$effect(() => {
		if (!onboarded || !appLifecycle.active) return;
		untrack(() => void reconcileNotifications());
	});

	$effect(() => {
		if (!onboarded) return;
		const watch = startGoogleHandoffWatch();
		return () => {
			void watch.then((stop) => stop());
		};
	});

	const toastOffset = $derived({
		...(screenChromeCovered()
			? {
					top: "calc(var(--safe-area-top) + 0.5rem)",
					bottom: "calc(var(--safe-area-bottom) + 0.5rem)",
				}
			: {
					top: `calc(max(var(--safe-area-top), ${topChromeClearance()}px, ${topBlurBarClearance()}px + var(--bar-content-gap)) + 0.5rem)`,
					bottom: `calc(max(var(--safe-area-bottom), ${bottomChromeClearance()}px, ${bottomBlurBarClearance()}px + var(--bar-content-gap)) + 0.5rem)`,
				}),
		left: "calc(var(--safe-area-left) + 1rem)",
		right: "calc(var(--safe-area-right) + 1rem)",
	});
</script>

<svelte:head>
	<link rel="icon" href={faviconPng} sizes="any" />
	<link rel="icon" href={faviconSvg} type="image/svg+xml" />
</svelte:head>
<div
	data-slot="safe-area-strip"
	class={[
		"fixed inset-x-0 top-0 z-safe-area",
		{
			"bg-background/50": !PUBLIC_TEST_INSETS,
			"bg-red-900": PUBLIC_TEST_INSETS,
		},
	]}
	style:height="var(--safe-area-top)"
></div>
<div
	data-slot="safe-area-strip"
	class={[
		"fixed inset-x-0 bottom-0 z-safe-area",
		{
			"bg-background/50": !PUBLIC_TEST_INSETS,
			"bg-red-900": PUBLIC_TEST_INSETS,
		},
	]}
	style:height="var(--safe-area-bottom)"
></div>
<BackdropBlurFilters />
<IconContext values={{ "aria-hidden": true }}>
	<div data-slot="toast-host" class="contents">
		<Toaster
			position="bottom-center"
			offset={toastOffset}
			mobileOffset={toastOffset}
			toastOptions={{ class: "toast" }}
			closeButton
			expand
			containerAriaLabel={t("shell.toaster.a11y.region")}
			closeButtonAriaLabel={t("shell.toaster.a11y.close")}
		/>
	</div>
	{@render children?.()}
	<RequestBlockedAlert />
	<SessionErrorAlert />
	<AccountStatusAlert />
	<CopyErrorConfirmAlert />
	<GoogleHandoffConfirmAlert />
	<EntitlementBypassAlert />
</IconContext>

import { goto } from "$app/navigation";
import { page } from "$app/state";
import { toast } from "svelte-sonner";

import { showErrorToast } from "#lib/api/error-toast.ts";
import { registerPushToken } from "#lib/api/settings/account.ts";
import { t } from "#lib/i18n/index.ts";
import { openExternalLink } from "#lib/platform/link-opener.ts";
import {
	addonFlow,
	addonInstallerAvailable,
	onAddonInstalled,
} from "#lib/updates/addon.svelte.ts";
import { FCM_COMPONENT } from "#lib/updates/components.ts";
import { manualInstallHref } from "#lib/updates/manual-install.ts";
import { relayGone } from "./delivery-dead";
import { pushFailures } from "./error-copy";
import { explainedPushError } from "./explained-error";
import {
	addonReady,
	currentFastSource,
	deletePushToken,
	fcmServiceInstalled,
	forgetRelay,
	mintPushToken,
	registerRelay,
	relayStatus,
	setFastSource,
	setMode,
} from "./index";
import {
	busy,
	notificationSettings,
	notificationState,
} from "./notification-state.svelte";
import { forgetPushRegistration, forgetRelayRegistration } from "./teardown";
import type { FastSource, NotificationMode, PushToken } from "./types";

const RELAY_STOPPED_TOAST_ID = "push-relay-stopped";

const NOTIFICATION_SETTINGS_PATH = "/settings/app/notifications";

let addonAttempts = 0;
let addonAttempt: number | null = null;
let stopWatchingAddonInstall: (() => void) | null = null;

export async function selectNotificationMode(
	mode: NotificationMode,
): Promise<void> {
	if (
		busy() ||
		!notificationSettings.enabled ||
		notificationState.mode === mode
	)
		return;
	abandonAddonAttempt();
	if (mode === "slow") await switchToSlow();
	else await switchToFast();
}

export async function readFastSource(): Promise<FastSource | null> {
	const source = await currentFastSource().catch(
		() => notificationState.fastSource,
	);
	notificationState.fastSource = source;
	return source;
}

export async function continueToAddon(): Promise<void> {
	const dialog = notificationState.addonDialog;
	notificationState.addonDialog = null;
	if (dialog === "manual") {
		openExternalLink(manualInstallHref(FCM_COMPONENT));
		return;
	}
	watchAddonInstall();
	await addonFlow(FCM_COMPONENT).installNow();
}

export function dismissAddonDialog(): void {
	notificationState.addonDialog = null;
}

export async function fallBackToSlow({
	error,
}: {
	error: unknown;
}): Promise<void> {
	try {
		await setMode("slow");
	} catch (failure) {
		showErrorToast({
			label: t(pushFailures.switchToSlowMode),
			error: failure,
		});
		return;
	}
	notificationState.mode = "slow";
	showErrorToast({
		label: t(pushFailures.enableFastMode),
		error: explainedPushError(error),
	});
}

export async function stopBrokenRelay(): Promise<void> {
	if (!(await resetBrokenRelay())) return;
	toast.error(t(pushFailures.relayStopped), {
		id: RELAY_STOPPED_TOAST_ID,
		action: {
			label: t(pushFailures.relayStoppedAction),
			onClick: openNotificationSettingsPage,
		},
	});
}

export async function freshPushToken(): Promise<PushToken> {
	await deletePushToken().catch(() => {});
	return await mintPushToken();
}

function openNotificationSettingsPage(): void {
	if (page.url.pathname === NOTIFICATION_SETTINGS_PATH) return;
	void goto(NOTIFICATION_SETTINGS_PATH).catch((error: unknown) => {
		console.error("Failed to open the notification settings", error);
	});
}

async function switchToFast(): Promise<void> {
	switch (await readFastSource()) {
		case "relay":
			await enableRelayFastMode();
			return;
		case "addon":
		case null:
			if (await fcmServiceInstalled()) await enableAddon();
			else offerAddonInstall();
			return;
	}
}

function offerAddonInstall(): void {
	notificationState.addonDialog = addonInstallerAvailable()
		? "install"
		: "manual";
}

function watchAddonInstall(): void {
	abandonAddonAttempt();
	addonAttempts += 1;
	const id = addonAttempts;
	addonAttempt = id;
	stopWatchingAddonInstall = onAddonInstalled({
		component: FCM_COMPONENT,
		listener: () => addonAttemptInstalled(id),
	});
}

function abandonAddonAttempt(): void {
	stopWatchingAddonInstall?.();
	stopWatchingAddonInstall = null;
	addonAttempt = null;
}

async function addonAttemptInstalled(id: number): Promise<void> {
	if (addonAttempt !== id || busy()) return;
	if (!(await fcmServiceInstalled())) return;
	if (addonAttempt !== id) return;
	abandonAddonAttempt();
	if (notificationSettings.enabled) await enableAddon();
}

async function enableAddon(): Promise<void> {
	const previous = notificationState.fastSource;
	notificationState.phase = "enablingFast";
	try {
		await addonReady();
		await registerPushToken(await freshPushToken());
		if (previous !== "addon") await setFastSource("addon");
		notificationState.fastSource = "addon";
		await setMode("fast");
		notificationState.mode = "fast";
		if (previous === "relay") await retireRelay();
	} catch (error) {
		showErrorToast({
			label: t(pushFailures.enableFastMode),
			error: explainedPushError(error),
		});
	} finally {
		notificationState.phase = "idle";
	}
}

async function enableRelayFastMode(): Promise<void> {
	notificationState.phase = "enablingFast";
	try {
		const { paired, broken } = await relayStatus();
		if (!paired || broken) {
			await stopBrokenRelay();
			return;
		}
		await registerRelay();
		await setMode("fast");
		notificationState.mode = "fast";
	} catch (error) {
		if (relayGone(error)) {
			await stopBrokenRelay();
			return;
		}
		showErrorToast({
			label: t(pushFailures.enableFastMode),
			error: explainedPushError(error),
		});
	} finally {
		notificationState.phase = "idle";
	}
}

async function retireRelay(): Promise<void> {
	await forgetRelayRegistration();
	await forgetRelay().catch((error: unknown) => {
		console.error("Failed to forget the fcm-relay pairing", error);
	});
}

async function resetBrokenRelay(): Promise<boolean> {
	await forgetRelayRegistration();
	try {
		await forgetRelay();
	} catch (error) {
		console.error("Failed to forget the fcm-relay pairing", error);
		return false;
	}
	notificationState.fastSource = null;
	notificationState.mode = "slow";
	return true;
}

async function switchToSlow(): Promise<void> {
	notificationState.phase = "working";
	try {
		await forgetPushRegistration();
		await setMode("slow");
		notificationState.mode = "slow";
		await deletePushToken().catch(() => {});
	} catch (error) {
		showErrorToast({ label: t(pushFailures.switchToSlowMode), error });
	} finally {
		notificationState.phase = "idle";
	}
}

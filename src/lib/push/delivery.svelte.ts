import { goto } from "$app/navigation";
import { page } from "$app/state";
import { toast } from "svelte-sonner";

import { showErrorToast } from "#lib/api/error-toast.ts";
import { registerPushToken } from "#lib/api/settings/account.ts";
import { type PlainMessageKey, t } from "#lib/i18n/index.ts";
import { openExternalLink } from "#lib/platform/link-opener.ts";
import {
	addonFlow,
	addonInstallerAvailable,
	onAddonInstalled,
} from "#lib/updates/addon.svelte.ts";
import { updateApp } from "#lib/updates/app-update.ts";
import { FCM_COMPONENT } from "#lib/updates/components.ts";
import { manualInstallHref } from "#lib/updates/manual-install.ts";
import { relayGone } from "./delivery-dead";
import { pushFailures } from "./error-copy";
import { explainedPushError } from "./explained-error";
import {
	addonReady,
	cancelRelaySetup,
	currentFastSource,
	currentMode,
	deletePushToken,
	enableRelay,
	fcmServiceInstalled,
	forgetRelay,
	maintainRelay,
	mintPushToken,
	pushErrorReason,
	registerRelay,
	relayStatus,
	setFastSource,
	setMode,
} from "./index";
import { switchNotifications } from "./master-switch";
import {
	busy,
	currentDelivery,
	deliversOnlyThroughRelay,
	notificationSettings,
	notificationState,
} from "./notification-state.svelte";
import {
	forgetAddonRegistration,
	forgetPushRegistration,
	forgetRelayPairing,
	forgetRelayRegistration,
} from "./teardown";
import type {
	DeliveryOption,
	FastSource,
	PushErrorReason,
	PushToken,
	RelayBreak,
	RelaySetupStage,
	RelayStatus,
	RelayStop,
} from "./types";

const RELAY_STOPPED_TOAST_ID = "push-relay-stopped";

const NOTIFICATION_SETTINGS_PATH = "/settings/app/notifications";

const SILENT_ENDS: ReadonlySet<PushErrorReason> = new Set<PushErrorReason>([
	"relayCancelled",
	"relayDistributorUnavailable",
]);

const ENROLLS_AGAIN: ReadonlySet<RelayBreak> = new Set<RelayBreak>([
	"account-changed",
	"relay-key-changed",
	"record-gone",
]);

const RELAY_HINTS: ReadonlyMap<PushErrorReason, PlainMessageKey> = new Map<
	PushErrorReason,
	PlainMessageKey
>([
	["relayNoDistributor", pushFailures.relayNoDistributor],
	["relayActionRequired", pushFailures.relayActionRequired],
	["relayServerUnavailable", pushFailures.relayServerUnavailable],
	["relayServerUnverified", pushFailures.relayServerUnverified],
	["relayDestinationRejected", pushFailures.relayDestinationRejected],
	["relayDestinationFull", pushFailures.relayDestinationFull],
	["relayEnrollmentExists", pushFailures.relayEnrollmentExists],
	["apnsRegistrationFailed", pushFailures.apnsRegistrationFailed],
]);

let addonAttempts = 0;
let addonAttempt: number | null = null;
let stopWatchingAddonInstall: (() => void) | null = null;
let relaySetupCancelled = false;

export async function selectDelivery(option: DeliveryOption): Promise<void> {
	if (busy() || !notificationSettings.enabled || currentDelivery() === option)
		return;
	abandonAddonAttempt();
	switch (option) {
		case "addon":
			await chooseAddon();
			return;
		case "relay":
			await chooseRelay();
			return;
		case "slow":
			await switchToSlow();
			return;
	}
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
	await turnOffWithoutFallback();
	toast.error(t(pushFailures.relayStopped), {
		id: RELAY_STOPPED_TOAST_ID,
		action: {
			label: t(pushFailures.relayStoppedAction),
			onClick: setUpRelayAgain,
		},
	});
}

export async function maintainRelayDelivery(): Promise<void> {
	const status = await maintainRelay().catch(() => null);
	if (status === null) return;
	const { paired, stopped } = status;
	if (stopped !== null) await reportStoppedRelay({ stopped, paired });
	else if (currentDelivery() === "relay") await followRelayBreak(status);
}

export async function recoverRelay(error: unknown): Promise<boolean> {
	switch (pushErrorReason(error)) {
		case "relayAccountChanged":
			await enrollRelayAgain();
			return true;
		case "relayUnpaired":
			await stopBrokenRelay();
			return true;
		default:
			return false;
	}
}

export async function freshPushToken(): Promise<PushToken> {
	await deletePushToken().catch(() => {});
	return await mintPushToken();
}

export async function agreeToRelay(): Promise<void> {
	if (busy() || !notificationState.relayConsentOpen) return;
	if (await turnOnRelay({ setUp: true }))
		notificationState.relayConsentOpen = false;
}

export function dismissRelayConsent(): void {
	notificationState.relayConsentOpen = false;
	if (notificationState.enabling !== "relay") return;
	relaySetupCancelled = true;
	void cancelRelaySetup().catch((error: unknown) => {
		console.error("Failed to cancel the push server setup", error);
	});
}

export function relaySetupReached(stage: RelaySetupStage): void {
	if (notificationState.enabling === "relay")
		notificationState.relaySetupStage = stage;
}

export async function chooseRelay(): Promise<void> {
	const status = await relayStatus().catch(() => null);
	if (status?.paired && !status.broken) {
		await turnOnRelay({ setUp: false });
		return;
	}
	if (status?.broken) await resetBrokenRelay();
	notificationState.relayConsentOpen = true;
}

function setUpRelayAgain(): void {
	if (busy()) return;
	notificationState.relayConsentOpen = true;
	if (page.url.pathname === NOTIFICATION_SETTINGS_PATH) return;
	void goto(NOTIFICATION_SETTINGS_PATH)
		.catch((error: unknown) => {
			console.error("Failed to open the notification settings", error);
		})
		.finally(() => {
			if (page.url.pathname !== NOTIFICATION_SETTINGS_PATH)
				dismissRelayConsent();
		});
}

async function chooseAddon(): Promise<void> {
	if (await fcmServiceInstalled()) await enableAddon();
	else offerAddonInstall();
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
	notificationState.enabling = "addon";
	try {
		const previous = await readFastSource();
		await addonReady();
		await registerPushToken(await freshPushToken());
		if (previous !== "addon") await setFastSource("addon");
		notificationState.fastSource = "addon";
		await setMode("fast");
		notificationState.mode = "fast";
		if (previous === "relay") await forgetRelayPairing();
	} catch (error) {
		showErrorToast({
			label: t(pushFailures.enableFastMode),
			error: explainedPushError(error),
		});
	} finally {
		notificationState.enabling = null;
	}
}

async function turnOnRelay({ setUp }: { setUp: boolean }): Promise<boolean> {
	notificationState.enabling = "relay";
	relaySetupCancelled = false;
	try {
		const retiresAddon =
			(await readFastSource()) === "addon" &&
			notificationState.mode === "fast";
		if (setUp) await enableRelay();
		if (relaySetupCancelled) return await abandonRelaySetup();
		await registerRelay();
		if (relaySetupCancelled) return await abandonRelaySetup();
		await setFastSource("relay");
		notificationState.fastSource = "relay";
		await setMode("fast");
		notificationState.mode = "fast";
		if (retiresAddon) await retireAddonToken();
		if (!notificationSettings.enabled)
			await switchNotifications({ enabled: true });
		return true;
	} catch (error) {
		await turnOffWithoutFallback();
		if (relayGone(error)) await stopBrokenRelay();
		else reportRelayFailure(error);
		return false;
	} finally {
		notificationState.enabling = null;
		notificationState.relaySetupStage = null;
	}
}

async function reportStoppedRelay({
	stopped,
	paired,
}: {
	stopped: RelayStop;
	paired: boolean;
}): Promise<void> {
	notificationState.mode = await currentMode().catch(() => "slow" as const);
	await readFastSource();
	if (!paired) await turnOffWithoutFallback();
	switch (stopped) {
		case "unverified":
			toast.error(t(pushFailures.relayStoppedUnverified), {
				id: RELAY_STOPPED_TOAST_ID,
			});
			return;
		case "outdated":
			offerAppUpdate();
			return;
		case "server-changed":
			toast.error(t(pushFailures.relayStoppedServerChanged), {
				id: RELAY_STOPPED_TOAST_ID,
			});
			return;
	}
}

function offerAppUpdate(): void {
	toast.error(t(pushFailures.relayStoppedOutdated), {
		id: RELAY_STOPPED_TOAST_ID,
		action: {
			label: t(pushFailures.relayUpdateAction),
			onClick: () => void updateApp(),
		},
	});
}

async function followRelayBreak({
	paired,
	broken,
}: RelayStatus): Promise<void> {
	if (broken === null && paired) return;
	if (broken === "endpoint-changed") return;
	if (broken !== null && ENROLLS_AGAIN.has(broken)) await enrollRelayAgain();
	else await stopBrokenRelay();
}

async function enrollRelayAgain(): Promise<void> {
	if ((await resetBrokenRelay()) && notificationSettings.enabled)
		await turnOnRelay({ setUp: true });
}

async function turnOffWithoutFallback(): Promise<void> {
	if (!deliversOnlyThroughRelay()) return;
	await switchNotifications({ enabled: false }).catch((error: unknown) => {
		console.error(
			"Failed to turn notifications off after they stopped",
			error,
		);
	});
}

async function abandonRelaySetup(): Promise<false> {
	await forgetRelayPairing();
	return false;
}

function reportRelayFailure(error: unknown): void {
	const reason = pushErrorReason(error);
	if (reason !== null && SILENT_ENDS.has(reason)) return;
	if (reason === "relayServerOutdated") {
		offerAppUpdate();
		return;
	}
	const hint = reason === null ? undefined : RELAY_HINTS.get(reason);
	if (hint === undefined)
		showErrorToast({
			label: t(pushFailures.enableFastMode),
			error: explainedPushError(error),
		});
	else toast.error(t(hint));
}

async function retireAddonToken(): Promise<void> {
	await forgetAddonRegistration();
	await deletePushToken().catch(() => {});
}

async function resetBrokenRelay(): Promise<boolean> {
	await forgetRelayRegistration();
	try {
		await forgetRelay();
	} catch (error) {
		console.error("Failed to forget the push server pairing", error);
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
		await readFastSource();
		await deletePushToken().catch(() => {});
	} catch (error) {
		showErrorToast({ label: t(pushFailures.switchToSlowMode), error });
	} finally {
		notificationState.phase = "idle";
	}
}

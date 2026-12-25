import { beforeEach, describe, expect, it, vi } from "vitest";

import { runningOn } from "#lib/test/platform.ts";
import {
	account,
	addon,
	appState,
	appUpdate,
	brokenBy,
	failureLabels,
	freshModule,
	granted,
	hintToast,
	nativeMode,
	navigation,
	order,
	paired,
	preferences,
	push,
	pushFailure,
	recordOrder,
	resetPushMocks,
	sonner,
	toastLabel,
	toasts,
	unpaired,
} from "./push-test-helpers";

vi.mock("./index", () => push);
vi.mock("./ios-delivery.svelte", () => ({ deliversDirectlyOnIos: () => true }));
vi.mock("#lib/updates/addon.svelte.ts", () => addon);
vi.mock("#lib/updates/app-update.ts", () => appUpdate);
vi.mock("#lib/api/settings/account.ts", () => account);
vi.mock("#lib/api/error-toast.ts", () => toasts);
vi.mock("#lib/app-data/preferences.svelte.ts", () => preferences);
vi.mock("svelte-sonner", () => sonner);
vi.mock("$app/navigation", () => navigation);
vi.mock("$app/state", () => appState);

beforeEach(() => {
	resetPushMocks();
	runningOn("ios");
	push.fastModeOptions.mockReturnValue(["relay"]);
	push.currentFastSource.mockResolvedValue(null);
	push.relayStatus.mockResolvedValue(unpaired);
	push.maintainRelay.mockResolvedValue(unpaired);
});

function delivering(): void {
	nativeMode("fast");
	push.currentFastSource.mockResolvedValue("relay");
	push.relayStatus.mockResolvedValue(paired);
	push.maintainRelay.mockResolvedValue(paired);
}

describe("turning notifications on where only the push server delivers", () => {
	beforeEach(() => {
		preferences.stored.notificationsEnabled = false;
	});

	it("asks for consent and stays off until it is given", async () => {
		const module = await freshModule();

		await module.toggleNotifications(true);

		expect(module.notificationSettings.relayConsentOpen).toBe(true);
		expect(module.notificationSettings.enabled).toBe(false);
		expect(module.notificationSettings.busy).toBe(false);
		expect(push.setNotificationsEnabled).not.toHaveBeenCalledWith(true);
		expect(push.enableRelay).not.toHaveBeenCalled();
	});

	it("turns on only once the push server delivers", async () => {
		recordOrder();
		const module = await freshModule();
		await module.toggleNotifications(true);

		await module.agreeToRelay();

		expect(order).toEqual([
			"enableRelay",
			"registerRelay",
			"source:relay",
			"enable",
			"arm",
		]);
		expect(module.notificationSettings.enabled).toBe(true);
		expect(module.notificationSettings.relayConsentOpen).toBe(false);
	});

	it("stays off when consent is declined", async () => {
		const module = await freshModule();
		await module.toggleNotifications(true);

		module.dismissRelayConsent();

		expect(module.notificationSettings.relayConsentOpen).toBe(false);
		expect(module.notificationSettings.enabled).toBe(false);
	});

	it("stays off with the consent open when the setup fails", async () => {
		push.enableRelay.mockRejectedValue(
			pushFailure("relayServerUnavailable"),
		);
		const module = await freshModule();
		await module.toggleNotifications(true);

		await module.agreeToRelay();

		expect(hintToast().label).toBe(failureLabels.relayServerUnavailable);
		expect(module.notificationSettings.relayConsentOpen).toBe(true);
		expect(module.notificationSettings.enabled).toBe(false);
	});

	it("stays off when the choice cannot be saved", async () => {
		preferences.setPreferences.mockRejectedValueOnce(new Error("disk"));
		const module = await freshModule();
		await module.toggleNotifications(true);

		await module.agreeToRelay();

		expect(push.setNotificationsEnabled).toHaveBeenLastCalledWith(false);
		expect(module.notificationSettings.enabled).toBe(false);
		expect(toastLabel()).toBe(failureLabels.enableFastMode);
	});

	it("asks for nothing when the permission is refused", async () => {
		push.requestNotificationPermission.mockResolvedValue({
			granted: false,
			state: "denied",
		});
		const module = await freshModule();

		await module.toggleNotifications(true);

		expect(module.notificationSettings.relayConsentOpen).toBe(false);
		expect(module.notificationSettings.enabled).toBe(false);
	});

	it("asks for consent once the permission was granted in iOS Settings", async () => {
		push.notificationPermission.mockResolvedValue({
			granted: false,
			state: "denied",
		});
		const module = await freshModule();
		await module.toggleNotifications(true);
		push.notificationPermission.mockResolvedValue(granted);

		await module.reconcileNotifications();

		expect(module.notificationSettings.relayConsentOpen).toBe(true);
		expect(module.notificationSettings.enabled).toBe(false);
	});

	it("turns on without asking again while the push server is still set up", async () => {
		push.relayStatus.mockResolvedValue(paired);
		const module = await freshModule();

		await module.toggleNotifications(true);

		expect(module.notificationSettings.relayConsentOpen).toBe(false);
		expect(push.enableRelay).not.toHaveBeenCalled();
		expect(push.registerRelay).toHaveBeenCalledOnce();
		expect(module.notificationSettings.enabled).toBe(true);
	});

	it("asks for consent again, with no failure, after notifications were turned off", async () => {
		preferences.stored.notificationsEnabled = true;
		delivering();
		const module = await freshModule();
		await module.reconcileNotifications();
		await module.toggleNotifications(false);
		push.relayStatus.mockResolvedValue(unpaired);

		await module.toggleNotifications(true);

		expect(module.notificationSettings.relayConsentOpen).toBe(true);
		expect(module.notificationSettings.enabled).toBe(false);
		expect(sonner.toast.error).not.toHaveBeenCalled();
		expect(toasts.showErrorToast).not.toHaveBeenCalled();
	});

	it("shows the push server as the delivery method before and after", async () => {
		const module = await freshModule();
		await module.reconcileNotifications();
		expect(module.notificationSettings.delivery).toBe("relay");

		await module.toggleNotifications(true);
		await module.agreeToRelay();

		expect(module.notificationSettings.delivery).toBe("relay");
	});
});

describe("notifications that stopped with no other delivery method left", () => {
	it.each([
		brokenBy("unregistered"),
		brokenBy("distributor-gone"),
		brokenBy("credential-rejected"),
		unpaired,
	])("turn off and offer to set them up again (%o)", async (status) => {
		delivering();
		push.maintainRelay.mockResolvedValue(status);
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(push.setNotificationsEnabled).toHaveBeenLastCalledWith(false);
		expect(module.notificationSettings.enabled).toBe(false);
		expect(hintToast().label).toBe(failureLabels.relayStopped);
	});

	it("turn off when they were on without a push server ever set up", async () => {
		const module = await freshModule();

		await module.reconcileNotifications();
		await module.reconcileNotifications();

		expect(module.notificationSettings.enabled).toBe(false);
		expect(sonner.toast.error).toHaveBeenCalledOnce();
	});

	it("come back on through the toast's action once agreed again", async () => {
		const module = await freshModule();
		await module.reconcileNotifications();

		hintToast().options?.action?.onClick();
		expect(module.notificationSettings.relayConsentOpen).toBe(true);
		await module.agreeToRelay();

		expect(module.notificationSettings.enabled).toBe(true);
	});

	it.each([
		["unverified", failureLabels.relayStoppedUnverified],
		["outdated", failureLabels.relayStoppedOutdated],
		["server-changed", failureLabels.relayStoppedServerChanged],
	] as const)("turn off and say why on %s", async (stopped, label) => {
		push.maintainRelay.mockResolvedValue({ ...unpaired, stopped });
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(module.notificationSettings.enabled).toBe(false);
		expect(hintToast().label).toBe(label);
		expect(sonner.toast.error).toHaveBeenCalledOnce();
	});

	it("turn off when enrolling again fails", async () => {
		delivering();
		push.maintainRelay.mockResolvedValue(brokenBy("record-gone"));
		push.enableRelay.mockRejectedValue(
			pushFailure("relayServerUnavailable"),
		);
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(module.notificationSettings.enabled).toBe(false);
		expect(hintToast().label).toBe(failureLabels.relayServerUnavailable);
	});

	it("stay on when enrolling again works", async () => {
		delivering();
		push.maintainRelay.mockResolvedValue(brokenBy("record-gone"));
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(push.enableRelay).toHaveBeenCalledOnce();
		expect(module.notificationSettings.enabled).toBe(true);
		expect(sonner.toast.error).not.toHaveBeenCalled();
	});

	it("stay off when they were turned off while the push server was being reset", async () => {
		delivering();
		const module = await freshModule();
		push.forgetRelay.mockImplementationOnce(() => {
			preferences.stored.notificationsEnabled = false;
			return Promise.resolve();
		});

		await module.recoverRelay(pushFailure("relayAccountChanged"));

		expect(push.enableRelay).not.toHaveBeenCalled();
		expect(module.notificationSettings.enabled).toBe(false);
	});
});

it("says why they stopped before a new setup and leaves the working notifications on", async () => {
	delivering();
	push.maintainRelay.mockResolvedValue({ ...paired, stopped: "unverified" });
	const module = await freshModule();

	await module.reconcileNotifications();

	expect(hintToast().label).toBe(failureLabels.relayStoppedUnverified);
	expect(sonner.toast.error).toHaveBeenCalledOnce();
	expect(module.notificationSettings.enabled).toBe(true);
	expect(push.setNotificationsEnabled).not.toHaveBeenCalledWith(false);
	expect(push.forgetRelay).not.toHaveBeenCalled();
});

it("leaves working notifications on", async () => {
	delivering();
	const module = await freshModule();

	await module.reconcileNotifications();

	expect(module.notificationSettings.enabled).toBe(true);
	expect(push.forgetRelay).not.toHaveBeenCalled();
	expect(sonner.toast.error).not.toHaveBeenCalled();
});

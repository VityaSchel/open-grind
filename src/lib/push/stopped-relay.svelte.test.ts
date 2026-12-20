import { beforeEach, describe, expect, it, vi } from "vitest";

import {
	account,
	addon,
	appState,
	appUpdate,
	brokenBy,
	failureLabels,
	freshModule,
	hintToast,
	navigation,
	order,
	preferences,
	push,
	pushFailure,
	recordOrder,
	resetPushMocks,
	sonner,
	toasts,
	unpaired,
} from "./push-test-helpers";

vi.mock("./index", () => push);
vi.mock("#lib/updates/addon.svelte.ts", () => addon);
vi.mock("#lib/api/settings/account.ts", () => account);
vi.mock("#lib/api/error-toast.ts", () => toasts);
vi.mock("#lib/app-data/preferences.svelte.ts", () => preferences);
vi.mock("svelte-sonner", () => sonner);
vi.mock("$app/navigation", () => navigation);
vi.mock("$app/state", () => appState);
vi.mock("#lib/updates/app-update.ts", () => appUpdate);

beforeEach(resetPushMocks);

function settled(): Promise<void> {
	return new Promise((resolve) => setTimeout(resolve, 0));
}

describe("a push server that stopped working", () => {
	it.each([
		brokenBy("unregistered"),
		brokenBy("distributor-gone"),
		brokenBy("credential-rejected"),
		unpaired,
	])(
		"resets it, falls back to Slow Mode and offers to set it up again (%o)",
		async (status) => {
			push.maintainRelay.mockResolvedValue(status);
			push.currentFastSource.mockResolvedValue("relay");
			push.currentMode.mockResolvedValue("fast");
			recordOrder();
			const module = await freshModule();

			await module.reconcileNotifications();

			expect(order).toContain("unregisterRelay");
			expect(order.indexOf("unregisterRelay")).toBeLessThan(
				order.indexOf("forgetRelay"),
			);
			expect(module.notificationSettings.mode).toBe("slow");
			expect(module.notificationSettings.fastSource).toBeNull();
			const { label, options } = hintToast();
			expect(label).toBe(failureLabels.relayStopped);
			expect(options?.action?.label).toBe(
				failureLabels.relayStoppedAction,
			);
		},
	);

	async function stoppedRelayToast() {
		push.maintainRelay.mockResolvedValue(brokenBy("unregistered"));
		push.currentFastSource.mockResolvedValue("relay");
		push.currentMode.mockResolvedValue("fast");
		const module = await freshModule();
		await module.reconcileNotifications();
		const { options } = hintToast();
		if (!options?.action) throw new Error("no toast action");
		push.relayStatus.mockResolvedValue(unpaired);
		vi.clearAllMocks();
		return { module, setUp: options.action.onClick };
	}

	it("asks for consent again on the notification settings when its action is taken on another page", async () => {
		appState.page.url = new URL("http://localhost/chat/42");
		const { module, setUp } = await stoppedRelayToast();

		setUp();
		await settled();

		expect(navigation.goto).toHaveBeenCalledWith(
			"/settings/app/notifications",
		);
		expect(module.notificationSettings.relayConsentOpen).toBe(true);
		expect(push.enableRelay).not.toHaveBeenCalled();
	});

	it("asks for consent again in place on the notification settings", async () => {
		appState.page.url = new URL(
			"http://localhost/settings/app/notifications",
		);
		const { module, setUp } = await stoppedRelayToast();

		setUp();
		await settled();

		expect(navigation.goto).not.toHaveBeenCalled();
		expect(module.notificationSettings.relayConsentOpen).toBe(true);
	});

	it("turns notifications back on when agreed after they were turned off", async () => {
		const { module, setUp } = await stoppedRelayToast();
		preferences.stored.notificationsEnabled = false;

		setUp();
		await settled();
		expect(module.notificationSettings.enabled).toBe(false);
		await module.agreeToRelay();

		expect(module.notificationSettings.enabled).toBe(true);
		expect(module.notificationSettings.delivery).toBe("relay");
	});

	it("leaves the consent closed when the notification settings do not open", async () => {
		appState.page.url = new URL("http://localhost/chat/42");
		navigation.goto.mockRejectedValue(new Error("navigation aborted"));
		vi.spyOn(console, "error").mockImplementation(() => undefined);
		const { module, setUp } = await stoppedRelayToast();

		setUp();
		await settled();

		expect(module.notificationSettings.relayConsentOpen).toBe(false);
	});

	it.each(["account-changed", "relay-key-changed", "record-gone"] as const)(
		"enrolls again without asking for consent when the break is %s",
		async (broken) => {
			push.maintainRelay.mockResolvedValue(brokenBy(broken));
			push.currentFastSource.mockResolvedValue("relay");
			push.currentMode.mockResolvedValue("fast");
			recordOrder();
			const module = await freshModule();

			await module.reconcileNotifications();

			expect(order).toEqual([
				"arm",
				"unregisterRelay",
				"forgetRelay",
				"enableRelay",
				"registerRelay",
				"source:relay",
				"enable",
			]);
			expect(module.notificationSettings.relayConsentOpen).toBe(false);
			expect(module.notificationSettings.delivery).toBe("relay");
			expect(sonner.toast.error).not.toHaveBeenCalled();
			expect(toasts.showErrorToast).not.toHaveBeenCalled();
		},
	);

	it("stays on Slow Mode and says why when enrolling again fails", async () => {
		push.maintainRelay.mockResolvedValue(brokenBy("record-gone"));
		push.enableRelay.mockRejectedValue(
			pushFailure("relayServerUnavailable"),
		);
		push.currentFastSource.mockResolvedValue("relay");
		push.currentMode.mockResolvedValue("fast");
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(module.notificationSettings.delivery).toBe("slow");
		expect(module.notificationSettings.enabling).toBeNull();
		expect(hintToast().label).toBe(failureLabels.relayServerUnavailable);
	});

	it("keeps Fast Mode quietly while Android still moves the pairing to a new endpoint", async () => {
		push.maintainRelay.mockResolvedValue(brokenBy("endpoint-changed"));
		push.currentFastSource.mockResolvedValue("relay");
		push.currentMode.mockResolvedValue("fast");
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(push.forgetRelay).not.toHaveBeenCalled();
		expect(push.enableRelay).not.toHaveBeenCalled();
		expect(module.notificationSettings.delivery).toBe("relay");
		expect(sonner.toast.error).not.toHaveBeenCalled();
	});

	it("follows Android to Slow Mode and says why when the server failed its security check", async () => {
		push.maintainRelay.mockResolvedValue({
			...unpaired,
			stopped: "unverified",
		});
		push.currentMode
			.mockResolvedValueOnce("fast")
			.mockResolvedValue("slow");
		push.currentFastSource
			.mockResolvedValueOnce("relay")
			.mockResolvedValue(null);
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(module.notificationSettings.delivery).toBe("slow");
		expect(module.notificationSettings.fastSource).toBeNull();
		expect(hintToast().label).toBe(failureLabels.relayStoppedUnverified);
		expect(hintToast().options?.action).toBeUndefined();
		expect(push.forgetRelay).not.toHaveBeenCalled();
		expect(push.unregisterRelay).not.toHaveBeenCalled();
		expect(push.enableRelay).not.toHaveBeenCalled();
	});

	it("says why Fast Mode stopped after Android already stopped it in the background", async () => {
		push.maintainRelay.mockResolvedValue({
			...unpaired,
			stopped: "unverified",
		});
		push.currentFastSource.mockResolvedValue(null);
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(hintToast().label).toBe(failureLabels.relayStoppedUnverified);
		expect(module.notificationSettings.delivery).toBe("slow");
	});

	it("follows Android to Slow Mode and asks for an update when this version no longer trusts the server", async () => {
		push.maintainRelay.mockResolvedValue({
			...unpaired,
			stopped: "outdated",
		});
		push.currentMode
			.mockResolvedValueOnce("fast")
			.mockResolvedValue("slow");
		push.currentFastSource
			.mockResolvedValueOnce("relay")
			.mockResolvedValue(null);
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(module.notificationSettings.delivery).toBe("slow");
		expect(module.notificationSettings.fastSource).toBeNull();
		expect(hintToast().label).toBe(failureLabels.relayStoppedOutdated);
		expect(hintToast().label).not.toBe(
			failureLabels.relayStoppedUnverified,
		);
		expect(push.forgetRelay).not.toHaveBeenCalled();
		expect(push.unregisterRelay).not.toHaveBeenCalled();
		expect(push.enableRelay).not.toHaveBeenCalled();
	});

	it("follows the app to Slow Mode and says once that this version uses another push server", async () => {
		push.maintainRelay
			.mockResolvedValueOnce({ ...unpaired, stopped: "server-changed" })
			.mockResolvedValue(unpaired);
		push.currentMode
			.mockResolvedValueOnce("fast")
			.mockResolvedValue("slow");
		push.currentFastSource
			.mockResolvedValueOnce("relay")
			.mockResolvedValue(null);
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(module.notificationSettings.delivery).toBe("slow");
		expect(module.notificationSettings.fastSource).toBeNull();
		expect(hintToast().label).toBe(failureLabels.relayStoppedServerChanged);
		expect(hintToast().options?.action).toBeUndefined();
		expect(push.forgetRelay).not.toHaveBeenCalled();
		expect(push.unregisterRelay).not.toHaveBeenCalled();
		expect(push.enableRelay).not.toHaveBeenCalled();

		await module.reconcileNotifications();

		expect(push.maintainRelay).toHaveBeenCalledTimes(2);
		expect(sonner.toast.error).toHaveBeenCalledOnce();
	});

	it("opens the app update from the outdated toast", async () => {
		push.maintainRelay.mockResolvedValue({
			...unpaired,
			stopped: "outdated",
		});
		push.currentFastSource.mockResolvedValue(null);
		const module = await freshModule();

		await module.reconcileNotifications();
		const action = hintToast().options?.action;

		expect(action?.label).toBe(failureLabels.relayUpdateAction);
		expect(appUpdate.updateApp).not.toHaveBeenCalled();
		action?.onClick();
		expect(appUpdate.updateApp).toHaveBeenCalledOnce();
	});

	it("leaves a broken pairing alone while Fast Mode is off", async () => {
		push.maintainRelay.mockResolvedValue(brokenBy("unregistered"));
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(push.maintainRelay).toHaveBeenCalledOnce();
		expect(push.forgetRelay).not.toHaveBeenCalled();
		expect(sonner.toast.error).not.toHaveBeenCalled();
	});

	it("leaves a working pairing alone", async () => {
		push.currentFastSource.mockResolvedValue("relay");
		push.currentMode.mockResolvedValue("fast");
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(push.maintainRelay).toHaveBeenCalled();
		expect(push.forgetRelay).not.toHaveBeenCalled();
		expect(push.addonReady).not.toHaveBeenCalled();
		expect(module.notificationSettings.mode).toBe("fast");
	});

	it("keeps Fast Mode and stays quiet when the pairing cannot be forgotten", async () => {
		push.maintainRelay.mockResolvedValue(brokenBy("unregistered"));
		push.forgetRelay.mockRejectedValue(new Error("ipc"));
		push.currentFastSource.mockResolvedValue("relay");
		push.currentMode.mockResolvedValue("fast");
		vi.spyOn(console, "error").mockImplementation(() => undefined);
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(module.notificationSettings.mode).toBe("fast");
		expect(sonner.toast.error).not.toHaveBeenCalled();
	});

	it("is not checked while notifications are off", async () => {
		preferences.stored.notificationsEnabled = false;
		push.currentFastSource.mockResolvedValue("relay");
		push.currentMode.mockResolvedValue("fast");
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(push.maintainRelay).not.toHaveBeenCalled();
	});
});

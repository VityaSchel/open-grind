import { beforeEach, describe, expect, it, vi } from "vitest";

import {
	account,
	addon,
	appState,
	configuredWith,
	failureLabels,
	freshModule,
	hintToast,
	inFast,
	navigation,
	order,
	preferences,
	push,
	pushFailure,
	recordOrder,
	resetPushMocks,
	sonner,
	toastDetails,
	toastLabel,
	toasts,
} from "./push-test-helpers";

vi.mock("./index", () => push);
vi.mock("#lib/updates/addon.svelte.ts", () => addon);
vi.mock("#lib/api/settings/account.ts", () => account);
vi.mock("#lib/api/error-toast.ts", () => toasts);
vi.mock("#lib/app-data/preferences.svelte.ts", () => preferences);
vi.mock("svelte-sonner", () => sonner);
vi.mock("$app/navigation", () => navigation);
vi.mock("$app/state", () => appState);

beforeEach(resetPushMocks);

function settled(): Promise<void> {
	return new Promise((resolve) => setTimeout(resolve, 0));
}

describe("tapping Fast Mode before any source is set up", () => {
	it("turns it on with the installed add-on and records the add-on as the source", async () => {
		const module = await configuredWith(null);
		recordOrder();

		await module.selectNotificationMode("fast");

		expect(order).toEqual(["delete", "register", "source:addon", "enable"]);
		expect(module.notificationSettings.fastSource).toBe("addon");
		expect(module.notificationSettings.mode).toBe("fast");
	});

	it("offers the add-on install when it is missing", async () => {
		push.fcmServiceInstalled.mockResolvedValue(false);
		const module = await configuredWith(null);

		await module.selectNotificationMode("fast");

		expect(module.notificationSettings.addonDialog).toBe("install");
		expect(push.setFastSource).not.toHaveBeenCalled();
	});
});

describe("tapping Fast Mode with fcm-relay set up", () => {
	it("registers the fcm-relay token with Grindr before it switches Fast Mode on", async () => {
		const module = await configuredWith("relay");
		recordOrder();

		await module.selectNotificationMode("fast");

		expect(order).toEqual(["registerRelay", "enable"]);
		expect(module.notificationSettings.mode).toBe("fast");
		expect(module.notificationSettings.phase).toBe("idle");
		expect(account.registerPushToken).not.toHaveBeenCalled();
	});

	it.each([
		{ paired: true, broken: true },
		{ paired: false, broken: false },
	])(
		"resets a pairing that stopped working and says so (%o)",
		async (status) => {
			push.relayStatus.mockResolvedValue(status);
			const module = await configuredWith("relay");
			recordOrder();

			await module.selectNotificationMode("fast");

			expect(order).toEqual(["unregisterRelay", "forgetRelay"]);
			expect(module.notificationSettings.fastSource).toBeNull();
			expect(module.notificationSettings.mode).toBe("slow");
			expect(hintToast().label).toBe(failureLabels.relayStopped);
		},
	);

	it("resets the pairing when Grindr now belongs to another account", async () => {
		push.registerRelay.mockRejectedValue(
			pushFailure("relayAccountChanged"),
		);
		const module = await configuredWith("relay");

		await module.selectNotificationMode("fast");

		expect(push.forgetRelay).toHaveBeenCalled();
		expect(push.setMode).not.toHaveBeenCalled();
		expect(module.notificationSettings.fastSource).toBeNull();
		expect(hintToast().label).toBe(failureLabels.relayStopped);
	});

	it("stays on Slow Mode and says why when Grindr refuses the token", async () => {
		const failure = pushFailure("relayRegisterFailed");
		push.registerRelay.mockRejectedValue(failure);
		const module = await configuredWith("relay");

		await module.selectNotificationMode("fast");

		expect(push.setMode).not.toHaveBeenCalled();
		expect(push.forgetRelay).not.toHaveBeenCalled();
		expect(module.notificationSettings.mode).toBe("slow");
		expect(module.notificationSettings.fastSource).toBe("relay");
		expect(toastLabel()).toBe(failureLabels.enableFastMode);
		expect(toastDetails()).toMatchObject({
			message: expect.stringMatching(/^Grindr didn't accept/),
			cause: failure,
		});
	});
});

describe("an fcm-relay that stopped working", () => {
	it.each([
		{ paired: true, broken: true },
		{ paired: false, broken: false },
	])(
		"resets it, falls back to Slow Mode and offers to set it up again (%o)",
		async (status) => {
			push.relayStatus.mockResolvedValue(status);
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
		push.relayStatus.mockResolvedValue({ paired: true, broken: true });
		push.currentFastSource.mockResolvedValue("relay");
		push.currentMode.mockResolvedValue("fast");
		const module = await freshModule();
		await module.reconcileNotifications();
		const { options } = hintToast();
		if (!options?.action) throw new Error("no toast action");
		return { module, act: options.action.onClick };
	}

	it("takes its action to the notification settings from any other page", async () => {
		appState.page.url = new URL("http://localhost/chat/42");
		const { act } = await stoppedRelayToast();

		act();
		await settled();

		expect(navigation.goto).toHaveBeenCalledWith(
			"/settings/app/notifications",
		);
	});

	it("stays put when the notification settings are already open", async () => {
		appState.page.url = new URL(
			"http://localhost/settings/app/notifications",
		);
		const { act } = await stoppedRelayToast();

		act();
		await settled();

		expect(navigation.goto).not.toHaveBeenCalled();
	});

	it("leaves a working pairing alone", async () => {
		push.currentFastSource.mockResolvedValue("relay");
		push.currentMode.mockResolvedValue("fast");
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(push.relayStatus).toHaveBeenCalled();
		expect(push.forgetRelay).not.toHaveBeenCalled();
		expect(push.addonReady).not.toHaveBeenCalled();
		expect(module.notificationSettings.mode).toBe("fast");
	});

	it("keeps Fast Mode and stays quiet when the pairing cannot be forgotten", async () => {
		push.relayStatus.mockResolvedValue({ paired: true, broken: true });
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

		expect(push.relayStatus).not.toHaveBeenCalled();
	});
});

describe("reconciling the Fast Mode source", () => {
	it("switches to Slow Mode when Fast Mode has no source", async () => {
		push.currentFastSource.mockResolvedValue(null);
		push.currentMode.mockResolvedValue("fast");
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(push.setMode).toHaveBeenCalledWith("slow");
		expect(module.notificationSettings.mode).toBe("slow");
		expect(push.addonReady).not.toHaveBeenCalled();
	});

	it("keeps the mode when Android cannot report the source", async () => {
		push.currentFastSource.mockRejectedValue(new Error("ipc"));
		push.currentMode.mockResolvedValue("fast");
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(push.setMode).not.toHaveBeenCalled();
		expect(module.notificationSettings.mode).toBe("fast");
	});

	it("learns the source and whether Google Play services are present", async () => {
		push.currentFastSource.mockResolvedValue("relay");
		push.playServicesAvailable.mockResolvedValue(false);
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(module.notificationSettings.fastSource).toBe("relay");
		expect(module.notificationSettings.playServices).toBe(false);
	});

	it("leaves the Google Play services answer unknown until Android gives one", async () => {
		push.playServicesAvailable.mockRejectedValue(new Error("ipc"));
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(module.notificationSettings.playServices).toBeNull();
	});

	it("asks nothing about sources where Fast Mode has none", async () => {
		push.fastModeOptions.mockReturnValue([]);
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(push.currentFastSource).not.toHaveBeenCalled();
		expect(push.playServicesAvailable).not.toHaveBeenCalled();
	});

	it("stays out of the way while Fast Mode turns on", async () => {
		const ready = Promise.withResolvers<void>();
		push.addonReady.mockReturnValue(ready.promise);
		const module = await configuredWith("addon");
		const choosing = module.selectNotificationMode("fast");
		await vi.waitFor(() => {
			expect(push.addonReady).toHaveBeenCalled();
		});

		await module.reconcileNotifications();

		expect(push.currentMode).not.toHaveBeenCalled();
		ready.resolve();
		await choosing;
	});
});

describe("notifications turned back on with fcm-relay", () => {
	beforeEach(() => {
		preferences.stored.notificationsEnabled = false;
		push.currentFastSource.mockResolvedValue("relay");
		push.currentMode.mockResolvedValue("fast");
		push.inFastMode.mockResolvedValue(true);
	});

	it("registers the fcm-relay token instead of minting an add-on one", async () => {
		const module = await freshModule();

		await module.toggleNotifications(true);

		expect(push.registerRelay).toHaveBeenCalledOnce();
		expect(push.mintPushToken).not.toHaveBeenCalled();
		expect(toasts.showErrorToast).not.toHaveBeenCalled();
	});

	it("resets a pairing that belongs to another account", async () => {
		push.registerRelay.mockRejectedValue(pushFailure("relayUnpaired"));
		const module = await freshModule();

		await module.toggleNotifications(true);

		expect(push.forgetRelay).toHaveBeenCalled();
		expect(hintToast().label).toBe(failureLabels.relayStopped);
		expect(module.notificationSettings.enabled).toBe(true);
	});

	it("falls back to Slow Mode when Grindr refuses the token", async () => {
		push.registerRelay.mockRejectedValue(new Error("offline"));
		const module = await freshModule();

		await module.toggleNotifications(true);

		expect(push.setMode).toHaveBeenCalledWith("slow");
		expect(push.forgetRelay).not.toHaveBeenCalled();
		expect(toastLabel()).toBe(failureLabels.enableFastMode);
	});
});

describe("leaving fcm-relay for Slow Mode or notifications off", () => {
	it("unregisters the fcm-relay token before Slow Mode and keeps the pairing", async () => {
		const module = await inFast("relay");
		recordOrder();

		await module.selectNotificationMode("slow");

		expect(order).toEqual(["unregisterRelay", "disable", "delete"]);
		expect(push.forgetRelay).not.toHaveBeenCalled();
		expect(module.notificationSettings.fastSource).toBe("relay");
		expect(account.unregisterPushToken).not.toHaveBeenCalled();
	});

	it("unregisters the fcm-relay token when notifications go off", async () => {
		const module = await inFast("relay");
		recordOrder();

		await module.toggleNotifications(false);

		expect(order).toEqual(["disarm", "unregisterRelay", "delete"]);
		expect(push.mintPushToken).not.toHaveBeenCalled();
	});
});

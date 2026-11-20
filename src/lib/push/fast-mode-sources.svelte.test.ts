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
	pushServer,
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

describe("choosing the FCM service add-on", () => {
	it("registers a fresh token, then records the add-on as the source, then switches Fast Mode on", async () => {
		push.currentFastSource.mockResolvedValue(null);
		const module = await configuredWith(null);
		recordOrder();

		await module.selectDelivery("addon");

		expect(order).toEqual(["delete", "register", "source:addon", "enable"]);
		expect(module.notificationSettings.delivery).toBe("addon");
	});

	it("retires the push server only after the add-on works", async () => {
		const module = await configuredWith("relay");
		recordOrder();

		await module.selectDelivery("addon");

		expect(order).toEqual([
			"delete",
			"register",
			"source:addon",
			"enable",
			"unregisterRelay",
			"forgetRelay",
		]);
	});

	it("keeps the push server when the add-on cannot register", async () => {
		account.registerPushToken.mockRejectedValue(new Error("500"));
		const module = await configuredWith("relay");

		await module.selectDelivery("addon");

		expect(push.setFastSource).not.toHaveBeenCalled();
		expect(push.forgetRelay).not.toHaveBeenCalled();
		expect(module.notificationSettings.fastSource).toBe("relay");
		expect(module.notificationSettings.busy).toBe(false);
		expect(toastLabel()).toBe(failureLabels.enableFastMode);
	});

	it("does nothing when the add-on already delivers Fast Mode", async () => {
		const module = await inFast("addon");

		await module.selectDelivery("addon");

		expect(push.addonReady).not.toHaveBeenCalled();
		expect(push.setFastSource).not.toHaveBeenCalled();
	});

	it("does nothing while notifications are off", async () => {
		const module = await configuredWith(null);
		preferences.stored.notificationsEnabled = false;

		await module.selectDelivery("addon");
		await module.selectDelivery("relay");

		expect(push.addonReady).not.toHaveBeenCalled();
		expect(push.enableRelay).not.toHaveBeenCalled();
	});
});

describe("choosing the push server", () => {
	beforeEach(() => {
		push.relayStatus.mockResolvedValue({ paired: false, broken: false });
	});

	it("sets it up, registers its token with Grindr, records it and switches Fast Mode on", async () => {
		const module = await configuredWith(null);
		recordOrder();

		await module.selectDelivery("relay");

		expect(order).toEqual([
			"enableRelay",
			"registerRelay",
			"source:relay",
			"enable",
		]);
		expect(module.notificationSettings.delivery).toBe("relay");
		expect(module.notificationSettings.busy).toBe(false);
	});

	it("spins on it while it sets up and blocks every other choice", async () => {
		const setup = Promise.withResolvers<void>();
		push.enableRelay.mockReturnValue(setup.promise);
		const module = await configuredWith(null);

		const choosing = module.selectDelivery("relay");
		await vi.waitFor(() => {
			expect(push.enableRelay).toHaveBeenCalled();
		});

		expect(module.notificationSettings.enabling).toBe("relay");
		await module.selectDelivery("addon");
		expect(push.addonReady).not.toHaveBeenCalled();
		setup.resolve();
		await choosing;
		expect(module.notificationSettings.enabling).toBeNull();
	});

	it("skips the setup when it is already set up", async () => {
		push.relayStatus.mockResolvedValue({ paired: true, broken: false });
		const module = await configuredWith("relay");
		recordOrder();

		await module.selectDelivery("relay");

		expect(order).toEqual(["registerRelay", "source:relay", "enable"]);
	});

	it("forgets a broken setup before it sets up again", async () => {
		push.relayStatus.mockResolvedValue({ paired: true, broken: true });
		const module = await configuredWith("relay");
		recordOrder();

		await module.selectDelivery("relay");

		expect(order).toEqual([
			"unregisterRelay",
			"forgetRelay",
			"enableRelay",
			"registerRelay",
			"source:relay",
			"enable",
		]);
		expect(sonner.toast.error).not.toHaveBeenCalled();
	});

	it("retires the add-on token once it delivers instead of the add-on", async () => {
		const module = await inFast("addon");
		recordOrder();

		await module.selectDelivery("relay");

		expect(order).toEqual([
			"enableRelay",
			"registerRelay",
			"source:relay",
			"enable",
			"unregister",
			"delete",
		]);
	});

	it.each(["relayCancelled", "relayDistributorUnavailable"] as const)(
		"ends quietly on %s",
		async (reason) => {
			push.enableRelay.mockRejectedValue(pushFailure(reason));
			const module = await configuredWith(null);

			await module.selectDelivery("relay");

			expect(toasts.showErrorToast).not.toHaveBeenCalled();
			expect(sonner.toast.error).not.toHaveBeenCalled();
			expect(module.notificationSettings.delivery).toBe("slow");
		},
	);

	it.each([
		["relayNoDistributor", failureLabels.relayNoDistributor],
		["relayActionRequired", failureLabels.relayActionRequired],
	] as const)("says what to do on %s", async (reason, label) => {
		push.enableRelay.mockRejectedValue(pushFailure(reason));
		const module = await configuredWith(null);

		await module.selectDelivery("relay");

		expect(hintToast().label).toBe(label);
		expect(toasts.showErrorToast).not.toHaveBeenCalled();
	});

	it("stays on Slow Mode and puts the reason in the toast details when Android can't set it up", async () => {
		const failure = pushFailure("unsupportedPlatform");
		push.enableRelay.mockRejectedValue(failure);
		const module = await configuredWith(null);

		await module.selectDelivery("relay");

		expect(push.registerRelay).not.toHaveBeenCalled();
		expect(push.setMode).not.toHaveBeenCalled();
		expect(module.notificationSettings.delivery).toBe("slow");
		expect(toastLabel()).toBe(failureLabels.enableFastMode);
		expect(toastDetails()).toMatchObject({
			message: "This build of Open Grind can't show notifications.",
			cause: failure,
		});
	});

	it("resets the setup when Grindr now belongs to another account", async () => {
		push.relayStatus.mockResolvedValue({ paired: true, broken: false });
		push.registerRelay.mockRejectedValue(
			pushFailure("relayAccountChanged"),
		);
		const module = await configuredWith("relay");

		await module.selectDelivery("relay");

		expect(push.forgetRelay).toHaveBeenCalled();
		expect(push.setMode).not.toHaveBeenCalled();
		expect(module.notificationSettings.fastSource).toBeNull();
		expect(hintToast().label).toBe(failureLabels.relayStopped);
	});

	it("stays on Slow Mode and says why when Grindr refuses the token", async () => {
		push.relayStatus.mockResolvedValue({ paired: true, broken: false });
		const failure = pushFailure("relayRegisterFailed");
		push.registerRelay.mockRejectedValue(failure);
		const module = await configuredWith("relay");

		await module.selectDelivery("relay");

		expect(push.setMode).not.toHaveBeenCalled();
		expect(push.forgetRelay).not.toHaveBeenCalled();
		expect(module.notificationSettings.delivery).toBe("slow");
		expect(toastLabel()).toBe(failureLabels.enableFastMode);
		expect(toastDetails()).toMatchObject({
			message: expect.stringMatching(/^Grindr didn't accept/),
			cause: failure,
		});
	});
});

describe("a push server that stopped working", () => {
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
		push.relayStatus.mockResolvedValue({ paired: false, broken: false });
		vi.clearAllMocks();
		return { module, setUp: options.action.onClick };
	}

	it("sets it up again from the notification settings when its action is taken on another page", async () => {
		appState.page.url = new URL("http://localhost/chat/42");
		const { setUp } = await stoppedRelayToast();

		setUp();
		await settled();

		expect(navigation.goto).toHaveBeenCalledWith(
			"/settings/app/notifications",
		);
		expect(push.enableRelay).toHaveBeenCalledOnce();
	});

	it("sets it up again in place on the notification settings", async () => {
		appState.page.url = new URL(
			"http://localhost/settings/app/notifications",
		);
		const { setUp } = await stoppedRelayToast();

		setUp();
		await settled();

		expect(navigation.goto).not.toHaveBeenCalled();
		expect(push.enableRelay).toHaveBeenCalledOnce();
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

	it("learns the source, whether Google Play services are present and which push server the app uses", async () => {
		push.currentFastSource.mockResolvedValue("relay");
		push.playServicesAvailable.mockResolvedValue(false);
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(module.notificationSettings.fastSource).toBe("relay");
		expect(module.notificationSettings.playServices).toBe(false);
		expect(module.notificationSettings.pushServer).toEqual(pushServer);
	});

	it("leaves the Google Play services and push server answers unknown until Android gives them", async () => {
		push.playServicesAvailable.mockRejectedValue(new Error("ipc"));
		push.pushServer.mockRejectedValue(new Error("ipc"));
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(module.notificationSettings.playServices).toBeNull();
		expect(module.notificationSettings.pushServer).toBeNull();
	});

	it("asks nothing about sources where Fast Mode has none", async () => {
		push.fastModeOptions.mockReturnValue([]);
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(push.currentFastSource).not.toHaveBeenCalled();
		expect(push.playServicesAvailable).not.toHaveBeenCalled();
		expect(push.pushServer).not.toHaveBeenCalled();
	});

	it("stays out of the way while a source turns on", async () => {
		const ready = Promise.withResolvers<void>();
		push.addonReady.mockReturnValue(ready.promise);
		const module = await configuredWith("addon");
		const choosing = module.selectDelivery("addon");
		await vi.waitFor(() => {
			expect(push.addonReady).toHaveBeenCalled();
		});

		await module.reconcileNotifications();

		expect(push.currentMode).not.toHaveBeenCalled();
		ready.resolve();
		await choosing;
	});
});

describe("notifications turned back on with the push server", () => {
	beforeEach(() => {
		preferences.stored.notificationsEnabled = false;
		push.currentFastSource.mockResolvedValue("relay");
		push.currentMode.mockResolvedValue("fast");
		push.inFastMode.mockResolvedValue(true);
	});

	it("registers the push server's token instead of minting an add-on one", async () => {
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

describe("leaving the push server for Slow Mode or notifications off", () => {
	it("unregisters its token before Slow Mode and keeps the pairing", async () => {
		const module = await inFast("relay");
		recordOrder();

		await module.selectDelivery("slow");

		expect(order).toEqual(["unregisterRelay", "disable", "delete"]);
		expect(push.forgetRelay).not.toHaveBeenCalled();
		expect(module.notificationSettings.fastSource).toBe("relay");
		expect(account.unregisterPushToken).not.toHaveBeenCalled();
	});

	it("unregisters its token when notifications go off", async () => {
		const module = await inFast("relay");
		recordOrder();

		await module.toggleNotifications(false);

		expect(order).toEqual(["disarm", "unregisterRelay", "delete"]);
		expect(push.mintPushToken).not.toHaveBeenCalled();
	});
});

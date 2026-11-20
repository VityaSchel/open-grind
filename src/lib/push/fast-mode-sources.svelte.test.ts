import { beforeEach, describe, expect, it, vi } from "vitest";

import {
	account,
	addon,
	appState,
	brokenBy,
	configuredWith,
	failureLabels,
	freshModule,
	hintToast,
	inFast,
	navigation,
	order,
	paired,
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
		push.relayStatus.mockResolvedValue(unpaired);
	});

	async function agreed(module: Awaited<ReturnType<typeof freshModule>>) {
		await module.selectDelivery("relay");
		await module.agreeToRelay();
	}

	it("asks for consent before anything reaches the server", async () => {
		const module = await configuredWith(null);

		await module.selectDelivery("relay");

		expect(module.notificationSettings.relayConsentOpen).toBe(true);
		expect(module.notificationSettings.busy).toBe(false);
		expect(push.enableRelay).not.toHaveBeenCalled();
		expect(push.setMode).not.toHaveBeenCalled();
	});

	it("keeps the previous option when consent is declined", async () => {
		const module = await inFast("addon");
		await module.selectDelivery("relay");

		module.dismissRelayConsent();

		expect(module.notificationSettings.relayConsentOpen).toBe(false);
		expect(module.notificationSettings.delivery).toBe("addon");
		expect(push.enableRelay).not.toHaveBeenCalled();
		expect(account.unregisterPushToken).not.toHaveBeenCalled();
	});

	it("sets it up once agreed, registers its token with Grindr, records it, switches Fast Mode on and closes the consent", async () => {
		const module = await configuredWith(null);
		recordOrder();

		await agreed(module);

		expect(order).toEqual([
			"enableRelay",
			"registerRelay",
			"source:relay",
			"enable",
		]);
		expect(module.notificationSettings.delivery).toBe("relay");
		expect(module.notificationSettings.relayConsentOpen).toBe(false);
		expect(module.notificationSettings.busy).toBe(false);
	});

	it("stays open and blocks every other choice while it sets up", async () => {
		const setup = Promise.withResolvers<void>();
		push.enableRelay.mockReturnValue(setup.promise);
		const module = await configuredWith(null);
		await module.selectDelivery("relay");

		const agreeing = module.agreeToRelay();
		await vi.waitFor(() => {
			expect(push.enableRelay).toHaveBeenCalled();
		});

		expect(module.notificationSettings.enabling).toBe("relay");
		await module.selectDelivery("addon");
		await module.agreeToRelay();
		expect(module.notificationSettings.relayConsentOpen).toBe(true);
		expect(push.addonReady).not.toHaveBeenCalled();
		expect(push.enableRelay).toHaveBeenCalledOnce();
		setup.resolve();
		await agreeing;
		expect(module.notificationSettings.enabling).toBeNull();
	});

	it("stops the setup and closes the consent when it is dismissed while it sets up", async () => {
		const setup = Promise.withResolvers<void>();
		push.enableRelay.mockReturnValue(setup.promise);
		push.cancelRelaySetup.mockImplementation(() => {
			setup.reject(pushFailure("relayCancelled"));
			return Promise.resolve();
		});
		const module = await configuredWith(null);
		await module.selectDelivery("relay");

		const agreeing = module.agreeToRelay();
		await vi.waitFor(() => {
			expect(push.enableRelay).toHaveBeenCalled();
		});
		module.dismissRelayConsent();
		await agreeing;

		expect(push.cancelRelaySetup).toHaveBeenCalledOnce();
		expect(module.notificationSettings.relayConsentOpen).toBe(false);
		expect(module.notificationSettings.enabling).toBeNull();
		expect(module.notificationSettings.delivery).toBe("slow");
		expect(push.registerRelay).not.toHaveBeenCalled();
		expect(toasts.showErrorToast).not.toHaveBeenCalled();
		expect(sonner.toast.error).not.toHaveBeenCalled();
	});

	it("undoes a setup the server confirmed just before it was dismissed", async () => {
		const setup = Promise.withResolvers<void>();
		const module = await configuredWith(null);
		await module.selectDelivery("relay");
		recordOrder();
		push.enableRelay.mockReturnValue(setup.promise);

		const agreeing = module.agreeToRelay();
		await vi.waitFor(() => {
			expect(push.enableRelay).toHaveBeenCalled();
		});
		module.dismissRelayConsent();
		setup.resolve();
		await agreeing;

		expect(order).toEqual(["unregisterRelay", "forgetRelay"]);
		expect(push.setMode).not.toHaveBeenCalled();
		expect(module.notificationSettings.delivery).toBe("slow");
	});

	it("ignores an agreement nobody was asked for", async () => {
		const module = await configuredWith(null);

		await module.agreeToRelay();

		expect(push.enableRelay).not.toHaveBeenCalled();
	});

	it("turns it back on without asking again when it is still set up", async () => {
		push.relayStatus.mockResolvedValue(paired);
		const module = await configuredWith("relay");
		recordOrder();

		await module.selectDelivery("relay");

		expect(order).toEqual(["registerRelay", "source:relay", "enable"]);
		expect(module.notificationSettings.relayConsentOpen).toBe(false);
	});

	it("forgets a broken setup before it asks for consent again", async () => {
		push.relayStatus.mockResolvedValue(brokenBy("unregistered"));
		const module = await configuredWith("relay");
		recordOrder();

		await module.selectDelivery("relay");

		expect(order).toEqual(["unregisterRelay", "forgetRelay"]);
		expect(module.notificationSettings.relayConsentOpen).toBe(true);
		expect(sonner.toast.error).not.toHaveBeenCalled();
	});

	it("retires the add-on token once it delivers instead of the add-on", async () => {
		const module = await inFast("addon");
		recordOrder();

		await agreed(module);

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
		"keeps the consent open and stays quiet on %s",
		async (reason) => {
			push.enableRelay.mockRejectedValue(pushFailure(reason));
			const module = await configuredWith(null);

			await agreed(module);

			expect(toasts.showErrorToast).not.toHaveBeenCalled();
			expect(sonner.toast.error).not.toHaveBeenCalled();
			expect(module.notificationSettings.relayConsentOpen).toBe(true);
			expect(module.notificationSettings.delivery).toBe("slow");
		},
	);

	it.each([
		["relayNoDistributor", failureLabels.relayNoDistributor],
		["relayActionRequired", failureLabels.relayActionRequired],
		["relayServerUnavailable", failureLabels.relayServerUnavailable],
		["relayServerUnverified", failureLabels.relayServerUnverified],
		["relayDestinationRejected", failureLabels.relayDestinationRejected],
		["relayDestinationFull", failureLabels.relayDestinationFull],
		["relayEnrollmentExists", failureLabels.relayEnrollmentExists],
	] as const)("says what to do on %s", async (reason, label) => {
		push.enableRelay.mockRejectedValue(pushFailure(reason));
		const module = await configuredWith(null);

		await agreed(module);

		expect(hintToast().label).toBe(label);
		expect(toasts.showErrorToast).not.toHaveBeenCalled();
	});

	it("keeps the consent open, stays on Slow Mode and puts the reason in the toast details when Android can't set it up", async () => {
		const failure = pushFailure("unsupportedPlatform");
		push.enableRelay.mockRejectedValue(failure);
		const module = await configuredWith(null);

		await agreed(module);

		expect(push.registerRelay).not.toHaveBeenCalled();
		expect(push.setMode).not.toHaveBeenCalled();
		expect(module.notificationSettings.delivery).toBe("slow");
		expect(module.notificationSettings.relayConsentOpen).toBe(true);
		expect(module.notificationSettings.busy).toBe(false);
		expect(toastLabel()).toBe(failureLabels.enableFastMode);
		expect(toastDetails()).toMatchObject({
			message: "This build of Open Grind can't show notifications.",
			cause: failure,
		});
	});

	it("resets the setup when Grindr now belongs to another account", async () => {
		push.relayStatus.mockResolvedValue(paired);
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
		push.relayStatus.mockResolvedValue(paired);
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
		push.maintainRelay.mockResolvedValue({ ...unpaired, unverified: true });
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
		push.maintainRelay.mockResolvedValue({ ...unpaired, unverified: true });
		push.currentFastSource.mockResolvedValue(null);
		const module = await freshModule();

		await module.reconcileNotifications();

		expect(hintToast().label).toBe(failureLabels.relayStoppedUnverified);
		expect(module.notificationSettings.delivery).toBe("slow");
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

	it("closes the consent when the notification permission was revoked", async () => {
		push.relayStatus.mockResolvedValue(unpaired);
		const module = await configuredWith(null);
		await module.selectDelivery("relay");
		push.notificationPermission.mockResolvedValue({
			granted: false,
			state: "denied",
		});

		await module.reconcileNotifications();

		expect(module.notificationSettings.relayConsentOpen).toBe(false);
		expect(module.notificationSettings.enabled).toBe(false);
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

	it("resets a pairing Android no longer has", async () => {
		push.registerRelay.mockRejectedValue(pushFailure("relayUnpaired"));
		const module = await freshModule();

		await module.toggleNotifications(true);

		expect(push.forgetRelay).toHaveBeenCalled();
		expect(hintToast().label).toBe(failureLabels.relayStopped);
		expect(module.notificationSettings.enabled).toBe(true);
	});

	it("enrolls a pairing that belongs to another account again for this one", async () => {
		push.registerRelay
			.mockRejectedValueOnce(pushFailure("relayAccountChanged"))
			.mockResolvedValue(undefined);
		const module = await freshModule();

		await module.toggleNotifications(true);

		expect(push.forgetRelay).toHaveBeenCalledOnce();
		expect(push.enableRelay).toHaveBeenCalledOnce();
		expect(module.notificationSettings.delivery).toBe("relay");
		expect(sonner.toast.error).not.toHaveBeenCalled();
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

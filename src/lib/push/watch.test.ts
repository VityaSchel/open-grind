import { beforeEach, describe, expect, it, vi } from "vitest";

import { runningOn } from "#lib/test/platform.ts";
import type {
	FastSource,
	PushErrorReason,
	PushSignal,
	PushToken,
	RelaySetupStage,
} from "./types";

type PushWatcher = (event: PushSignal) => void;

const goto = vi.hoisted(() => vi.fn<(route: string) => Promise<void>>());
const signOut = vi.hoisted(() => ({
	onSignOut: vi.fn<(release: () => Promise<void>) => void>(),
}));
const account = vi.hoisted(() => ({
	registerPushToken: vi.fn<(token: PushToken) => Promise<void>>(),
}));
const teardown = vi.hoisted(() => ({
	forgetFastAddonRegistration: vi.fn<() => Promise<void>>(),
	forgetPushRegistration: vi.fn<() => Promise<void>>(),
	forgetRelayRegistration: vi.fn<() => Promise<void>>(),
}));
const notifications = vi.hoisted(() => ({
	reconcileNotifications: vi.fn<() => Promise<void>>(),
}));
const delivery = vi.hoisted(() => ({
	fallBackToSlow: vi.fn<(args: { error: unknown }) => Promise<void>>(),
	recoverRelay: vi.fn<(error: unknown) => Promise<boolean>>(),
	relaySetupReached: vi.fn<(stage: RelaySetupStage) => void>(),
}));
const categories = vi.hoisted(() => ({
	loadNotificationCategories: vi.fn<() => Promise<void>>(),
}));
const chatWithdrawals = vi.hoisted(() => ({
	watchChatWithdrawals: vi.fn<() => Promise<(() => void)[]>>(),
}));
const readSync = vi.hoisted(() => ({
	recheckReadsWhileAway: vi.fn<() => () => void>(),
	resyncWhileShown: vi.fn<() => Promise<void>>(),
}));
const focusListeners = vi.hoisted(
	() => [] as ((event: { payload: boolean }) => void)[],
);
const push = vi.hoisted(() => ({
	currentFastSource: vi.fn<() => Promise<FastSource | null>>(),
	fastModeOptions: vi.fn<() => FastSource[]>(),
	fcmServiceInstalled: vi.fn<() => Promise<boolean>>(),
	inFastMode: vi.fn<() => Promise<boolean>>(),
	mintPushToken: vi.fn<() => Promise<PushToken>>(),
	notificationsEnabled: vi.fn<() => Promise<boolean>>(),
	pushAvailableHere: vi.fn(() => true),
	pushErrorReason: vi.fn<(error: unknown) => PushErrorReason | null>(),
	registerRelay: vi.fn<() => Promise<void>>(),
	takePushDeeplink: vi.fn<() => Promise<string | null>>(),
	watchPush: vi.fn<(watcher: PushWatcher) => Promise<void>>(),
}));

const iosDelivery = vi.hoisted(() => ({
	deliversThroughHelperOnIos: vi.fn(() => false),
}));

vi.mock("$app/navigation", () => ({ goto }));
vi.mock("#lib/api/sign-out.ts", () => signOut);
vi.mock("#lib/api/settings/account.ts", () => account);
vi.mock("./teardown", () => teardown);
vi.mock("./notifications.svelte", () => notifications);
vi.mock("./delivery.svelte", () => delivery);
vi.mock("./categories.svelte", () => categories);
vi.mock("./chat-withdrawals", () => chatWithdrawals);
vi.mock("./read-sync", () => readSync);
vi.mock("./index", () => push);
vi.mock("./ios-delivery.svelte", () => iosDelivery);
vi.mock("@tauri-apps/api/window", () => ({
	getCurrentWindow: () => ({
		onFocusChanged: (listener: (event: { payload: boolean }) => void) => {
			focusListeners.push(listener);
			return Promise.resolve(() => {});
		},
	}),
}));

const token: PushToken = {
	token: "fid:APA91b",
	vendorProvidedIdentifier: "fid",
};

async function freshModule() {
	vi.resetModules();
	return await import("./watch");
}

async function signOutRelease(): Promise<() => Promise<void>> {
	const module = await freshModule();
	await module.startPushWatch();
	const [release] = signOut.onSignOut.mock.lastCall ?? [];
	if (!release) throw new Error("no sign-out release registered");
	vi.clearAllMocks();
	return release;
}

beforeEach(() => {
	vi.clearAllMocks();
	runningOn("android");
	focusListeners.length = 0;
	goto.mockResolvedValue(undefined);
	push.pushAvailableHere.mockReturnValue(true);
	iosDelivery.deliversThroughHelperOnIos.mockReturnValue(false);
	push.inFastMode.mockResolvedValue(true);
	push.currentFastSource.mockResolvedValue("addon");
	push.fastModeOptions.mockReturnValue(["addon", "relay"]);
	push.registerRelay.mockResolvedValue(undefined);
	push.fcmServiceInstalled.mockResolvedValue(true);
	push.mintPushToken.mockResolvedValue(token);
	push.notificationsEnabled.mockResolvedValue(true);
	push.takePushDeeplink.mockResolvedValue(null);
	push.watchPush.mockResolvedValue(undefined);
	push.pushErrorReason.mockReturnValue("failed");
	account.registerPushToken.mockResolvedValue(undefined);
	teardown.forgetFastAddonRegistration.mockResolvedValue(undefined);
	teardown.forgetPushRegistration.mockResolvedValue(undefined);
	teardown.forgetRelayRegistration.mockResolvedValue(undefined);
	delivery.fallBackToSlow.mockResolvedValue(undefined);
	delivery.recoverRelay.mockResolvedValue(false);
	notifications.reconcileNotifications.mockResolvedValue(undefined);
	categories.loadNotificationCategories.mockResolvedValue(undefined);
	chatWithdrawals.watchChatWithdrawals.mockResolvedValue([]);
	vi.spyOn(console, "error").mockImplementation(() => undefined);
});

describe("watching push", () => {
	it("stays out of the way where push cannot work", async () => {
		push.pushAvailableHere.mockReturnValue(false);
		const module = await freshModule();

		await module.startPushWatch();

		expect(push.watchPush).not.toHaveBeenCalled();
		expect(signOut.onSignOut).not.toHaveBeenCalled();
		expect(categories.loadNotificationCategories).not.toHaveBeenCalled();
		expect(chatWithdrawals.watchChatWithdrawals).not.toHaveBeenCalled();
	});

	it("opens the chat of a notification tapped in Open Grind Notifications, and nothing more", async () => {
		runningOn("ios");
		push.pushAvailableHere.mockReturnValue(false);
		iosDelivery.deliversThroughHelperOnIos.mockReturnValue(true);
		push.takePushDeeplink
			.mockResolvedValueOnce("grindr://conversation?id=1:2")
			.mockResolvedValueOnce("grindr://taps-inbox");
		const module = await freshModule();

		await module.startPushWatch();

		expect(goto).toHaveBeenCalledExactlyOnceWith("/chat/1%3A2");

		const [watcher] = push.watchPush.mock.calls[0] ?? [];
		watcher?.({
			deeplinkPending: true,
			tokenChanged: false,
			setupStage: null,
		});
		await vi.waitFor(() => {
			expect(goto).toHaveBeenLastCalledWith("/interest/taps");
		});
		expect(signOut.onSignOut).not.toHaveBeenCalled();
		expect(chatWithdrawals.watchChatWithdrawals).not.toHaveBeenCalled();
		expect(notifications.reconcileNotifications).not.toHaveBeenCalled();
		expect(categories.loadNotificationCategories).not.toHaveBeenCalled();
		expect(account.registerPushToken).not.toHaveBeenCalled();
	});

	it("rechecks notifications each time a desktop window regains focus", async () => {
		runningOn("macos");
		const module = await freshModule();
		await module.startPushWatch();
		vi.clearAllMocks();

		for (const listener of focusListeners) listener({ payload: false });
		expect(notifications.reconcileNotifications).not.toHaveBeenCalled();

		for (const listener of focusListeners) listener({ payload: true });
		expect(notifications.reconcileNotifications).toHaveBeenCalledOnce();
		expect(categories.loadNotificationCategories).toHaveBeenCalledOnce();
		expect(readSync.resyncWhileShown).toHaveBeenCalledOnce();
	});

	it("rechecks reads made elsewhere while a desktop window is away", async () => {
		runningOn("macos");
		const module = await freshModule();

		await module.startPushWatch();

		expect(readSync.recheckReadsWhileAway).toHaveBeenCalledOnce();
	});

	it("listens for window focus only on desktop", async () => {
		const module = await freshModule();

		await module.startPushWatch();

		expect(focusListeners).toHaveLength(0);
		expect(readSync.recheckReadsWhileAway).not.toHaveBeenCalled();
	});

	it("clears chats the websocket reports unsent or deleted while the app runs", async () => {
		const module = await freshModule();

		await module.startPushWatch();

		expect(chatWithdrawals.watchChatWithdrawals).toHaveBeenCalledOnce();
	});

	it("reconciles with Android before it touches the registration", async () => {
		const order: string[] = [];
		notifications.reconcileNotifications.mockImplementation(() => {
			order.push("reconcile");
			return Promise.resolve();
		});
		account.registerPushToken.mockImplementation(() => {
			order.push("register");
			return Promise.resolve();
		});
		const module = await freshModule();

		await module.startPushWatch();

		expect(order).toEqual(["reconcile", "register"]);
	});

	it("applies a tap setting changed on another device", async () => {
		const module = await freshModule();

		await module.startPushWatch();

		expect(categories.loadNotificationCategories).toHaveBeenCalled();
	});

	it("does not re-register a device whose owner turned notifications off", async () => {
		push.notificationsEnabled.mockResolvedValue(false);
		const module = await freshModule();

		await module.startPushWatch();

		expect(account.registerPushToken).not.toHaveBeenCalled();
	});

	it("opens a deeplink that arrived while the webview was dead", async () => {
		push.takePushDeeplink.mockResolvedValue(
			"grindr://conversation?id=1:2&senderId=2",
		);
		const module = await freshModule();

		await module.startPushWatch();

		expect(goto).toHaveBeenCalledWith("/chat/1%3A2");
	});

	it("counts a tapped notification as opening until its chat has opened", async () => {
		const module = await freshModule();
		const opening = await import("./opening-deeplink");
		const seenWhileOpening: boolean[] = [];
		push.takePushDeeplink.mockImplementation(() => {
			seenWhileOpening.push(opening.openingPushDeeplink());
			return Promise.resolve("grindr://conversation?id=1:2&senderId=2");
		});
		goto.mockImplementation(() => {
			seenWhileOpening.push(opening.openingPushDeeplink());
			return Promise.resolve();
		});
		const opened = vi.fn();
		opening.onPushDeeplinkOpened(opened);

		await module.startPushWatch();

		expect(seenWhileOpening).toEqual([true, true]);
		expect(opening.openingPushDeeplink()).toBe(false);
		expect(opened).toHaveBeenCalledOnce();
	});

	it("keeps going when navigation to a deeplink fails", async () => {
		push.takePushDeeplink.mockResolvedValue(
			"grindr://conversation?id=1:2&senderId=2",
		);
		goto.mockRejectedValue(new Error("navigation aborted"));
		const module = await freshModule();

		await module.startPushWatch();

		expect(account.registerPushToken).toHaveBeenCalledWith(token);
	});

	it("leaves the token alone in Slow mode", async () => {
		push.inFastMode.mockResolvedValue(false);
		const module = await freshModule();

		await module.startPushWatch();

		expect(push.mintPushToken).not.toHaveBeenCalled();
		expect(account.registerPushToken).not.toHaveBeenCalled();
	});

	it("hands a push server setup stage to the setup and does nothing else", async () => {
		const module = await freshModule();
		await module.startPushWatch();
		const [watcher] = push.watchPush.mock.calls[0] ?? [];
		vi.clearAllMocks();

		watcher?.({
			deeplinkPending: false,
			tokenChanged: false,
			setupStage: "waiting-for-proof",
		});

		expect(delivery.relaySetupReached).toHaveBeenCalledExactlyOnceWith(
			"waiting-for-proof",
		);
		expect(push.takePushDeeplink).not.toHaveBeenCalled();
		expect(push.inFastMode).not.toHaveBeenCalled();
	});

	it("registers the rotated token when the add-on reports one", async () => {
		const module = await freshModule();
		await module.startPushWatch();
		account.registerPushToken.mockClear();

		const [watcher] = push.watchPush.mock.calls[0] ?? [];
		watcher?.({
			deeplinkPending: false,
			tokenChanged: true,
			setupStage: null,
		});
		await vi.waitFor(() => {
			expect(account.registerPushToken).toHaveBeenCalledWith(token);
		});
	});
});

describe("losing Fast mode", () => {
	it.each([
		"addonUntrusted",
		"addonDisabled",
		"addonRefused",
		"addonOutdated",
		"addonHidden",
		"untrustedCaller",
		"firebaseUnavailable",
	] as const)("falls back to Slow mode on %s", async (reason) => {
		const error = new Error(reason);
		account.registerPushToken.mockRejectedValue(error);
		push.pushErrorReason.mockReturnValue(reason);
		const module = await freshModule();

		await module.startPushWatch();

		expect(delivery.fallBackToSlow).toHaveBeenCalledWith({ error });
	});

	it("falls back to Slow mode once the add-on is uninstalled", async () => {
		account.registerPushToken.mockRejectedValue(new Error("unbound"));
		push.pushErrorReason.mockReturnValue("addonUnavailable");
		push.fcmServiceInstalled.mockResolvedValue(false);
		const module = await freshModule();

		await module.startPushWatch();

		expect(delivery.fallBackToSlow).toHaveBeenCalled();
	});

	it("keeps Fast mode through a dropped connection to an add-on that is still installed", async () => {
		account.registerPushToken.mockRejectedValue(new Error("unbound"));
		push.pushErrorReason.mockReturnValue("addonUnavailable");
		const module = await freshModule();

		await module.startPushWatch();

		expect(delivery.fallBackToSlow).not.toHaveBeenCalled();
	});

	it.each(["addonTurnedOff", "addonBlocked"] as const)(
		"keeps Fast mode while an installed add-on cannot be reached (%s)",
		async (reason) => {
			account.registerPushToken.mockRejectedValue(new Error(reason));
			push.pushErrorReason.mockReturnValue(reason);
			const module = await freshModule();

			await module.startPushWatch();

			expect(delivery.fallBackToSlow).not.toHaveBeenCalled();
		},
	);

	it("keeps Fast mode through a failure the add-on did not cause", async () => {
		account.registerPushToken.mockRejectedValue(new Error("offline"));
		push.pushErrorReason.mockReturnValue(null);
		const module = await freshModule();

		await module.startPushWatch();

		expect(delivery.fallBackToSlow).not.toHaveBeenCalled();
	});

	it("falls back to Slow mode on any failure to register a rotated token", async () => {
		const module = await freshModule();
		await module.startPushWatch();
		const error = new Error("offline");
		account.registerPushToken.mockRejectedValue(error);
		push.pushErrorReason.mockReturnValue(null);

		const [watcher] = push.watchPush.mock.calls[0] ?? [];
		watcher?.({
			deeplinkPending: false,
			tokenChanged: true,
			setupStage: null,
		});
		await vi.waitFor(() => {
			expect(delivery.fallBackToSlow).toHaveBeenCalledWith({ error });
		});
	});
});

describe("keeping the fcm-relay token registered", () => {
	beforeEach(() => {
		push.currentFastSource.mockResolvedValue("relay");
	});

	it("registers the fcm-relay token instead of minting an add-on one", async () => {
		const module = await freshModule();

		await module.startPushWatch();

		expect(push.registerRelay).toHaveBeenCalledOnce();
		expect(push.mintPushToken).not.toHaveBeenCalled();
		expect(account.registerPushToken).not.toHaveBeenCalled();
	});

	it("registers again when Android reports a changed token", async () => {
		const module = await freshModule();
		await module.startPushWatch();
		push.registerRelay.mockClear();

		const [watcher] = push.watchPush.mock.calls[0] ?? [];
		watcher?.({
			deeplinkPending: false,
			tokenChanged: true,
			setupStage: null,
		});
		await vi.waitFor(() => {
			expect(push.registerRelay).toHaveBeenCalledOnce();
		});
	});

	it("hands a failed registration to the pairing recovery and keeps Fast Mode", async () => {
		const failure = new Error("relayAccountChanged");
		push.registerRelay.mockRejectedValue(failure);
		const module = await freshModule();

		await module.startPushWatch();

		expect(delivery.recoverRelay).toHaveBeenCalledExactlyOnceWith(failure);
		expect(delivery.fallBackToSlow).not.toHaveBeenCalled();
	});

	it("registers nothing when Fast Mode has no source", async () => {
		push.currentFastSource.mockResolvedValue(null);
		const module = await freshModule();

		await module.startPushWatch();

		expect(push.registerRelay).not.toHaveBeenCalled();
		expect(push.mintPushToken).not.toHaveBeenCalled();
	});

	it("does not register while notifications are off", async () => {
		push.notificationsEnabled.mockResolvedValue(false);
		const module = await freshModule();

		await module.startPushWatch();

		expect(push.registerRelay).not.toHaveBeenCalled();
	});
});

describe("the sign-out release", () => {
	it("drops the add-on registration while notifications are on", async () => {
		const release = await signOutRelease();

		await release();

		expect(teardown.forgetFastAddonRegistration).toHaveBeenCalledOnce();
	});

	it("does not mint a fresh token when notifications are off", async () => {
		const release = await signOutRelease();
		push.notificationsEnabled.mockResolvedValue(false);

		await release();

		expect(teardown.forgetFastAddonRegistration).not.toHaveBeenCalled();
		expect(push.mintPushToken).not.toHaveBeenCalled();
	});

	it("unregisters fcm-relay tokens whatever the mode or notification state", async () => {
		const release = await signOutRelease();
		push.notificationsEnabled.mockResolvedValue(false);
		push.inFastMode.mockResolvedValue(false);
		push.currentFastSource.mockResolvedValue(null);

		await release();

		expect(teardown.forgetRelayRegistration).toHaveBeenCalledOnce();
	});

	it("unregisters fcm-relay tokens once when fcm-relay delivers Fast Mode", async () => {
		const release = await signOutRelease();
		push.currentFastSource.mockResolvedValue("relay");

		await release();

		expect(teardown.forgetRelayRegistration).toHaveBeenCalledOnce();
		expect(teardown.forgetFastAddonRegistration).not.toHaveBeenCalled();
		expect(teardown.forgetPushRegistration).not.toHaveBeenCalled();
	});

	it("leaves fcm-relay alone where Fast Mode cannot use it", async () => {
		const release = await signOutRelease();
		push.fastModeOptions.mockReturnValue([]);

		await release();

		expect(teardown.forgetRelayRegistration).not.toHaveBeenCalled();
	});

	it("is the same release however often the watch starts", async () => {
		const module = await freshModule();

		await module.startPushWatch();
		await module.startPushWatch();

		const [first, second] = signOut.onSignOut.mock.calls;
		expect(first?.[0]).toBe(second?.[0]);
	});
});

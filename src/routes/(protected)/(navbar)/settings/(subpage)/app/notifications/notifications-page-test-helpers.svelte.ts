import { render, screen } from "@testing-library/svelte";
import { SvelteSet } from "svelte/reactivity";
import { vi } from "vitest";

import { runningOn } from "#lib/test/platform.ts";
import type * as AccountApi from "#lib/api/settings/account.ts";
import type * as HelperApi from "#lib/push/helper.ts";
import type * as PushApi from "#lib/push/index.ts";
import type {
	FastSource,
	PushCategory,
	PushErrorReason,
	PushToken,
} from "#lib/push/types.ts";
import type NotificationsPage from "./+page.svelte";

type InstallListener = () => Promise<void>;

const settled = () => Promise.resolve();

const actualPush = await vi.importActual<typeof PushApi>("#lib/push/index.ts");

export class PushFailure extends Error {
	constructor(readonly reason: PushErrorReason) {
		super(reason);
	}
}

export const PUSH_SERVER = {
	host: "push.opengrind.org",
	privacyPolicy: "https://opengrind.org/privacy#push-opengrind-org",
};

const UNPAIRED = { paired: false, broken: null, stopped: null };

export const token: PushToken = {
	token: "fid:APA91b",
	vendorProvidedIdentifier: "fid",
};

export const push = {
	addonReady: vi.fn(settled),
	cancelRelaySetup: vi.fn(settled),
	enableRelay: vi.fn(settled),
	currentFastSource: vi.fn<typeof PushApi.currentFastSource>(),
	currentMode: vi.fn<typeof PushApi.currentMode>(),
	deletePushToken: vi.fn(settled),
	fastModeOptions: actualPush.fastModeOptions,
	fcmServiceInstalled: vi.fn<typeof PushApi.fcmServiceInstalled>(),
	forgetRelay: vi.fn(settled),
	inFastMode: vi.fn<typeof PushApi.inFastMode>(),
	maintainRelay: vi.fn<typeof PushApi.maintainRelay>(),
	mintPushToken: vi.fn<typeof PushApi.mintPushToken>(),
	notificationPermission: vi.fn<typeof PushApi.notificationPermission>(),
	openNotificationSettings: vi.fn(settled),
	openPushCategorySettings: vi.fn(settled),
	playServicesAvailable: vi.fn<typeof PushApi.playServicesAvailable>(),
	pushAvailableHere: actualPush.pushAvailableHere,
	pushCategories: vi.fn<typeof PushApi.pushCategories>(),
	pushServer: vi.fn<typeof PushApi.pushServer>(),
	pushErrorReason: (error: unknown): PushErrorReason | null =>
		error instanceof PushFailure ? error.reason : null,
	registerRelay: vi.fn(settled),
	relayStatus: vi.fn<typeof PushApi.relayStatus>(),
	requestNotificationPermission:
		vi.fn<typeof PushApi.requestNotificationPermission>(),
	setFastSource: vi.fn(settled),
	setMode: vi.fn(settled),
	setNotificationsEnabled: vi.fn(settled),
	setPushCategory: vi.fn(settled),
	unregisterRelay: vi.fn(settled),
};

export const helper = {
	helperState: vi.fn<typeof HelperApi.helperState>(),
	turnOnHelper: vi.fn<typeof HelperApi.turnOnHelper>(),
	cancelHelperPairing: vi.fn<typeof HelperApi.cancelHelperPairing>(),
	turnOffHelper: vi.fn<typeof HelperApi.turnOffHelper>(),
	followHelperState: vi.fn<typeof HelperApi.followHelperState>(),
	followHelperStops: vi.fn<typeof HelperApi.followHelperStops>(),
};

export const account = {
	getPushSettings: vi.fn<typeof AccountApi.getPushSettings>(),
	registerPushToken: vi.fn(settled),
	setPushSettings: vi.fn(settled),
	unregisterPushToken: vi.fn(settled),
};

export const stored = $state({ notificationsEnabled: true });

export const appLifecycle = $state({ active: true });

export const preferences = {
	getPreferences: () => Promise.resolve({ ...stored }),
	preferencesLoaded: () => true,
	preferencesSnapshot: () => stored,
	setPreferences: (next: { notificationsEnabled?: boolean }) => {
		Object.assign(stored, next);
		return Promise.resolve();
	},
};

const installListeners = new SvelteSet<InstallListener>();

export const installNow = vi.fn(settled);

export const addon = {
	addonFlow: () => ({ installNow }),
	addonInstallerAvailable: vi.fn(() => true),
	onAddonInstalled: ({ listener }: { listener: InstallListener }) => {
		installListeners.add(listener);
		return () => {
			installListeners.delete(listener);
		};
	},
};

export async function addonInstalled(): Promise<void> {
	await Promise.all([...installListeners].map((listener) => listener()));
}

export const installedFromFdroid = vi.fn(() => false);
export const showErrorToast = vi.fn();
export const openExternalLink = vi.fn();
export const hintToast = vi.fn();

export function categories(
	...overrides: Partial<PushCategory>[]
): PushCategory[] {
	return (["messages", "taps"] as const).map((category, index) => ({
		category,
		enabled: true,
		systemBlocked: false,
		...overrides[index],
	}));
}

export function inMode(mode: "slow" | "fast"): void {
	push.currentMode.mockResolvedValue(mode);
	push.inFastMode.mockResolvedValue(mode === "fast");
}

async function resetNotificationState(): Promise<void> {
	const { notificationState } =
		await import("#lib/push/notification-state.svelte.ts");
	Object.assign(notificationState, {
		phase: "idle",
		enabling: null,
		permissionPending: false,
		addonDialog: null,
		fastSource: null,
		playServices: null,
		pushServer: null,
		relayConsentOpen: false,
	});
}

export async function resetNotificationsPage(): Promise<void> {
	vi.resetAllMocks();
	stored.notificationsEnabled = true;
	appLifecycle.active = true;
	installListeners.clear();
	runningOn("android");
	helper.helperState.mockResolvedValue("notApplicable");
	helper.followHelperState.mockReturnValue(() => {});
	helper.followHelperStops.mockReturnValue(() => {});
	installedFromFdroid.mockReturnValue(false);
	addon.addonInstallerAvailable.mockReturnValue(true);
	inMode("slow");
	push.currentFastSource.mockResolvedValue("addon");
	push.playServicesAvailable.mockResolvedValue(true);
	push.pushServer.mockResolvedValue(PUSH_SERVER);
	push.relayStatus.mockResolvedValue(UNPAIRED);
	push.maintainRelay.mockResolvedValue(UNPAIRED);
	push.fcmServiceInstalled.mockResolvedValue(true);
	push.notificationPermission.mockResolvedValue({
		granted: true,
		state: "granted",
	});
	push.requestNotificationPermission.mockResolvedValue({
		granted: true,
		state: "granted",
	});
	push.mintPushToken.mockResolvedValue(token);
	push.pushCategories.mockResolvedValue(categories());
	account.getPushSettings.mockResolvedValue({ tapPushNotification: true });
	const { notificationCategories } =
		await import("#lib/push/categories.svelte.ts");
	const { reconcileNotifications } =
		await import("#lib/push/notifications.svelte.ts");
	notificationCategories.list = [];
	await resetNotificationState();
	await reconcileNotifications();
	vi.clearAllMocks();
}

export async function withFastSource(source: FastSource | null): Promise<void> {
	push.currentFastSource.mockResolvedValue(source);
	const { reconcileNotifications } =
		await import("#lib/push/notifications.svelte.ts");
	await reconcileNotifications();
}

export async function opened(page: typeof NotificationsPage) {
	render(page);
	await screen.findByRole("switch", { name: "Received taps" });
	return {
		master: screen.getByRole("switch", { name: "Enable notifications" }),
		delivery: screen.getByRole("listbox", { name: "Delivery mode" }),
		addon: screen.getByRole("option", { name: /^FCM service add-on/ }),
		relay: screen.getByRole("option", {
			name: /^push\.opengrind\.org \+ UnifiedPush/,
		}),
		slow: screen.getByRole("option", { name: /^Slow Mode/ }),
		messages: screen.getByRole("switch", { name: "New messages" }),
		taps: screen.getByRole("switch", { name: "Received taps" }),
	};
}

export function checked(control: HTMLElement): string | null {
	return control.getAttribute(
		control.getAttribute("role") === "option"
			? "aria-selected"
			: "aria-checked",
	);
}

export function disabled(control: HTMLElement): boolean {
	return (
		control.matches(":disabled") ||
		control.getAttribute("aria-disabled") === "true"
	);
}

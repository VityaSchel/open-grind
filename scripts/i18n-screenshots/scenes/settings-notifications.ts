import type { Page } from "@playwright/test";

import { animationsFinished } from "../../../e2e/support/app";
import type { HelperState } from "../../../src/lib/push/helper";
import { showsLoading } from "../settle";
import {
	type NativeOverride,
	type NativeOverrides,
	overrideNative,
} from "../stubs";
import type { Scene } from ".";
import { ALERT, emitEvent } from "./drive";
import { press } from "./press";
import { addingToast, holdToast, waitForNewToast } from "./toast";
import { visit } from "./visit";

const GRANTED = { granted: true, state: "granted" };
const NOTIFICATIONS_PATH = "/settings/app/notifications";
const CATEGORIES = [
	{ category: "messages", enabled: true, systemBlocked: false },
	{ category: "taps", enabled: true, systemBlocked: false },
];
const ONBOARDED = { onboardingComplete: true };
const UNPAIRED = { paired: false, broken: null, stopped: null };
const PAIRED = { ...UNPAIRED, paired: true };
const RELAY_SETUP_FAILURES = [
	["relayNoDistributor", "relay-no-distributor"],
	["relayActionRequired", "relay-action-required"],
	["relayServerUnavailable", "relay-server-unavailable"],
	["relayServerUnverified", "relay-server-unverified"],
	["relayDestinationRejected", "relay-destination-rejected"],
	["relayDestinationFull", "relay-destination-full"],
	["relayEnrollmentExists", "relay-enrollment-exists"],
] as const;
const PUSH_SERVER = {
	host: "push.opengrind.org",
	official: true,
	privacyPolicy: "https://opengrind.org/privacy#push-opengrind-org",
};
const SELF_HOSTED_SERVER = {
	host: "push.example.net",
	official: false,
	privacyPolicy: null,
};

function pushRejection(reason: string): NativeOverride {
	return { reject: { kind: "Push", message: { reason } } };
}

const DESKTOP_PUSH: NativeOverrides = {
	push_notification_permission: { answer: GRANTED },
	push_request_notification_permission: { answer: GRANTED },
	push_categories: { answer: CATEGORIES },
};

const ANDROID_PUSH: NativeOverrides = {
	...DESKTOP_PUSH,
	push_mode: { answer: "slow" },
	push_fast_source: { answer: null },
	push_play_services: { answer: true },
	push_server: { answer: PUSH_SERVER },
	push_relay_status: { answer: UNPAIRED },
	push_relay_maintain: { answer: UNPAIRED },
};

const RELAY_PAIRED: NativeOverrides = {
	...ANDROID_PUSH,
	push_mode: { answer: "fast" },
	push_fast_source: { answer: "relay" },
	push_relay_status: { answer: PAIRED },
	push_relay_maintain: { answer: PAIRED },
};

function notificationsSwitch(page: Page) {
	return page.getByRole("switch", { name: "Enable notifications" });
}

function openNotifications(page: Page): Promise<void> {
	return visit({
		page,
		path: NOTIFICATIONS_PATH,
		ready: notificationsSwitch(page),
	});
}

async function enableNotifications({
	page,
	unlocks,
}: {
	page: Page;
	unlocks: string;
}): Promise<void> {
	await visit({
		page,
		path: NOTIFICATIONS_PATH,
		ready: page.getByRole("switch", { name: unlocks }),
	});
	await press(notificationsSwitch(page));
	await page
		.getByRole("switch", { name: unlocks, disabled: false })
		.waitFor();
}

function relayConsent(page: Page) {
	return page.getByRole("dialog", { name: "Turn on notifications?" });
}

async function askRelayConsent({
	page,
	host = PUSH_SERVER.host,
}: {
	page: Page;
	host?: string;
}): Promise<void> {
	await press(page.getByRole("option", { name: `${host} + UnifiedPush` }));
	await relayConsent(page).waitFor();
	await animationsFinished(relayConsent(page));
}

async function failRelaySetup(page: Page): Promise<void> {
	await waitForNewToast({
		page,
		action: () =>
			press(
				relayConsent(page).getByRole("button", {
					name: "Agree and continue",
				}),
			),
	});
	await holdToast(page);
}

const enableAndroidNotifications = (page: Page) =>
	enableNotifications({ page, unlocks: "New messages" });

const enableDesktopNotifications = (page: Page) =>
	enableNotifications({ page, unlocks: "Received taps" });

export const androidNotifications: Scene = {
	platform: "phone",
	native: ANDROID_PUSH,
	preferences: ONBOARDED,
	views: [
		{
			id: "settings/notifications",
			drive: async (page) => {
				await enableAndroidNotifications(page);
				await page.getByText("Not available in Slow Mode").waitFor();
			},
		},
		{
			id: "settings/notifications/addon",
			screen: "settings/notifications",
			drive: async (page) => {
				await press(
					page.getByRole("option", { name: "FCM service add-on" }),
				);
				await page
					.getByRole("alertdialog", {
						name: "Install push notifications add-on",
					})
					.waitFor();
			},
		},
	],
};

export const relayConsentSheet: Scene = {
	platform: "phone",
	native: ANDROID_PUSH,
	preferences: ONBOARDED,
	views: [
		{
			id: "settings/notifications/relay-consent",
			screen: "settings/notifications",
			drive: async (page) => {
				await enableAndroidNotifications(page);
				await askRelayConsent({ page });
			},
		},
	],
};

export const relayConsentSheetSelfHosted: Scene = {
	platform: "phone",
	native: { ...ANDROID_PUSH, push_server: { answer: SELF_HOSTED_SERVER } },
	preferences: ONBOARDED,
	views: [
		{
			id: "settings/notifications/self-hosted",
			drive: async (page) => {
				await enableAndroidNotifications(page);
				await page.getByText("Not available in Slow Mode").waitFor();
			},
		},
		{
			id: "settings/notifications/relay-consent-self-hosted",
			screen: "settings/notifications/self-hosted",
			drive: (page) =>
				askRelayConsent({ page, host: SELF_HOSTED_SERVER.host }),
		},
	],
};

export const relaySetupFailures: Scene = {
	platform: "phone",
	native: {
		...ANDROID_PUSH,
		push_relay_enable: {
			sequence: RELAY_SETUP_FAILURES.map(([reason]) =>
				pushRejection(reason),
			),
		},
	},
	preferences: ONBOARDED,
	views: [
		{
			id: "settings/notifications/relay-no-distributor",
			screen: "settings/notifications",
			survivesLocaleSwitch: false,
			drive: async (page) => {
				await enableAndroidNotifications(page);
				await askRelayConsent({ page });
				await failRelaySetup(page);
			},
		},
		...RELAY_SETUP_FAILURES.slice(1).map(([, view]) => ({
			id: `settings/notifications/${view}`,
			screen: "settings/notifications",
			survivesLocaleSwitch: false,
			drive: failRelaySetup,
		})),
	],
};

export const notificationsWithoutPlayServices: Scene = {
	platform: "phone",
	native: { ...ANDROID_PUSH, push_play_services: { answer: false } },
	preferences: ONBOARDED,
	views: [
		{
			id: "settings/notifications/without-play-services",
			drive: async (page) => {
				await enableAndroidNotifications(page);
				await page
					.getByRole("option", {
						name: "push.opengrind.org + UnifiedPush",
					})
					.waitFor();
			},
		},
	],
};

export const relayStopped: Scene = {
	platform: "phone",
	native: {
		...RELAY_PAIRED,
		push_relay_register: pushRejection("relayUnpaired"),
	},
	preferences: ONBOARDED,
	views: [
		{
			id: "settings/notifications/relay-stopped",
			screen: "settings/notifications",
			survivesLocaleSwitch: false,
			drive: async (page) => {
				await openNotifications(page);
				await addingToast({
					page,
					action: () => press(notificationsSwitch(page)),
				});
			},
		},
	],
};

export const relayUnverified: Scene = {
	platform: "phone",
	native: {
		...ANDROID_PUSH,
		push_relay_maintain: { answer: { ...UNPAIRED, stopped: "unverified" } },
	},
	preferences: { ...ONBOARDED, notificationsEnabled: true },
	views: [
		{
			id: "settings/notifications/relay-unverified",
			screen: "settings/notifications",
			survivesLocaleSwitch: false,
			drive: async (page) => {
				await addingToast({
					page,
					action: () => openNotifications(page),
				});
			},
		},
	],
};

export const relayOutdated: Scene = {
	platform: "phone",
	native: {
		...ANDROID_PUSH,
		push_relay_maintain: { answer: { ...UNPAIRED, stopped: "outdated" } },
	},
	preferences: { ...ONBOARDED, notificationsEnabled: true },
	views: [
		{
			id: "settings/notifications/relay-outdated",
			screen: "settings/notifications",
			survivesLocaleSwitch: false,
			drive: async (page) => {
				await addingToast({
					page,
					action: () => openNotifications(page),
				});
			},
		},
	],
};

export const relayServerChanged: Scene = {
	platform: "phone",
	native: {
		...ANDROID_PUSH,
		push_relay_maintain: {
			answer: { ...UNPAIRED, stopped: "server-changed" },
		},
	},
	preferences: { ...ONBOARDED, notificationsEnabled: true },
	views: [
		{
			id: "settings/notifications/relay-server-changed",
			screen: "settings/notifications",
			survivesLocaleSwitch: false,
			drive: async (page) => {
				await addingToast({
					page,
					action: () => openNotifications(page),
				});
			},
		},
	],
};

export const notificationCategoryFailure: Scene = {
	platform: "desktop",
	native: { ...DESKTOP_PUSH, push_set_category: pushRejection("failed") },
	views: [
		{
			id: "settings/notifications/category-failed",
			screen: "settings/notifications/macos",
			survivesLocaleSwitch: false,
			drive: async (page) => {
				await enableDesktopNotifications(page);
				await addingToast({
					page,
					action: () =>
						press(
							page.getByRole("switch", { name: "New messages" }),
						),
				});
			},
		},
	],
};

export const macosNotifications: Scene = {
	platform: "desktop",
	native: DESKTOP_PUSH,
	views: [
		{
			id: "settings/notifications/macos",
			drive: enableDesktopNotifications,
		},
	],
};

export const iosNotifications: Scene = {
	platform: "phone",
	shim: "ios",
	views: [
		{
			id: "settings/notifications/ios",
			drive: (page) =>
				visit({
					page,
					path: NOTIFICATIONS_PATH,
					ready: page.getByText(/supported on this platform/),
				}),
		},
	],
};

function visitHelperFastMode(page: Page): Promise<void> {
	return visit({
		page,
		path: NOTIFICATIONS_PATH,
		ready: page.getByText(/Fast Mode/),
	});
}

function helperFastMode({
	state,
	id,
	loading = false,
}: {
	state: HelperState;
	id: string;
	loading?: boolean;
}): Scene {
	return {
		platform: "phone",
		shim: "ios",
		native: { push_helper_state: { answer: { state } } },
		views: [
			{
				id,
				drive: (page) => {
					if (loading) showsLoading(page);
					return visitHelperFastMode(page);
				},
			},
		],
	};
}

export const helperFastModeStates: Scene[] = [
	helperFastMode({
		state: "notInstalled",
		id: "settings/notifications/helper-not-installed",
	}),
	helperFastMode({
		state: "unavailable",
		id: "settings/notifications/helper-unavailable",
	}),
	helperFastMode({ state: "off", id: "settings/notifications/helper-off" }),
	helperFastMode({
		state: "pairing",
		id: "settings/notifications/helper-pairing",
		loading: true,
	}),
	helperFastMode({
		state: "paired",
		id: "settings/notifications/helper-paired",
	}),
	helperFastMode({
		state: "pairAgain",
		id: "settings/notifications/helper-pair-again",
	}),
	helperFastMode({
		state: "missing",
		id: "settings/notifications/helper-missing",
	}),
];

function helperFastModeNotice({
	state,
	event,
	id,
}: {
	state: HelperState;
	event: string;
	id: string;
}): Scene {
	return {
		platform: "phone",
		shim: "ios",
		native: { push_helper_state: { answer: { state } } },
		views: [
			{ id, drive: visitHelperFastMode },
			{
				id: `${id}/toast`,
				screen: id,
				survivesLocaleSwitch: false,
				drive: (page) =>
					addingToast({
						page,
						action: () => emitEvent({ page, event, payload: null }),
					}),
			},
		],
	};
}

export const helperFastModeNotices: Scene[] = [
	helperFastModeNotice({
		state: "stopped",
		event: "push-helper-stopped",
		id: "settings/notifications/helper-stopped",
	}),
	helperFastModeNotice({
		state: "outdated",
		event: "push-helper-outdated",
		id: "settings/notifications/helper-outdated",
	}),
	helperFastModeNotice({
		state: "damaged",
		event: "push-helper-damaged",
		id: "settings/notifications/helper-damaged",
	}),
];

export const helperMissingToast: Scene = {
	platform: "phone",
	shim: "ios",
	native: { push_helper_state: { answer: { state: "stopped" } } },
	views: [
		{
			id: "settings/notifications/helper-missing/toast",
			screen: "settings/notifications/helper-stopped",
			survivesLocaleSwitch: false,
			drive: async (page) => {
				await visitHelperFastMode(page);
				await addingToast({
					page,
					action: () =>
						emitEvent({
							page,
							event: "push-helper-missing",
							payload: null,
						}),
				});
			},
		},
	],
};

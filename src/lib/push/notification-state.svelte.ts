import { preferencesSnapshot } from "#lib/app-data/preferences.svelte.ts";
import { currentPlatform } from "#lib/platform/os.ts";
import { deliversDirectlyOnIos } from "./ios-delivery.svelte";
import type {
	DeliveryOption,
	FastSource,
	NotificationMode,
	PushServer,
	RelaySetupStage,
} from "./types";

type Phase = "idle" | "working";

type AddonDialog = "install" | "manual";

export const notificationState = $state<{
	mode: NotificationMode;
	phase: Phase;
	enabling: FastSource | null;
	permissionPending: boolean;
	addonDialog: AddonDialog | null;
	fastSource: FastSource | null;
	playServices: boolean | null;
	pushServer: PushServer | null;
	relayConsentOpen: boolean;
	relaySetupStage: RelaySetupStage | null;
}>({
	mode: "slow",
	phase: "idle",
	enabling: null,
	permissionPending: false,
	addonDialog: null,
	fastSource: null,
	playServices: null,
	pushServer: null,
	relayConsentOpen: false,
	relaySetupStage: null,
});

export function offersDeliveryModes(): boolean {
	switch (currentPlatform()) {
		case "android":
			return true;
		case "ios":
			return deliversDirectlyOnIos();
		case "linux":
		case "macos":
		case "windows":
			return false;
	}
}

export function offersSlowMode(): boolean {
	switch (currentPlatform()) {
		case "android":
			return true;
		case "ios":
		case "linux":
		case "macos":
		case "windows":
			return false;
	}
}

export function deliversOnlyThroughRelay(): boolean {
	return offersDeliveryModes() && !offersSlowMode();
}

export function busy(): boolean {
	return (
		notificationState.phase !== "idle" ||
		notificationState.enabling !== null ||
		notificationState.permissionPending
	);
}

export function currentDelivery(): DeliveryOption | null {
	if (deliversOnlyThroughRelay()) return "relay";
	return notificationState.mode === "slow"
		? "slow"
		: notificationState.fastSource;
}

export const notificationSettings = {
	get enabled(): boolean {
		return preferencesSnapshot().notificationsEnabled;
	},
	get mode(): NotificationMode {
		return notificationState.mode;
	},
	get delivery(): DeliveryOption | null {
		return currentDelivery();
	},
	get phase(): Phase {
		return notificationState.phase;
	},
	get enabling(): FastSource | null {
		return notificationState.enabling;
	},
	get permissionPending(): boolean {
		return notificationState.permissionPending;
	},
	get busy(): boolean {
		return busy();
	},
	get addonDialog(): AddonDialog | null {
		return notificationState.addonDialog;
	},
	get fastSource(): FastSource | null {
		return notificationState.fastSource;
	},
	get playServices(): boolean | null {
		return notificationState.playServices;
	},
	get pushServer(): PushServer | null {
		return notificationState.pushServer;
	},
	get relayConsentOpen(): boolean {
		return notificationState.relayConsentOpen;
	},
	get relaySetupStage(): RelaySetupStage | null {
		return notificationState.relaySetupStage;
	},
};

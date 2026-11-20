import { preferencesSnapshot } from "#lib/app-data/preferences.svelte.ts";
import { currentPlatform } from "#lib/platform/os.ts";
import type { FastSource, NotificationMode } from "./types";

type Phase = "idle" | "enablingFast" | "working";

type AddonDialog = "install" | "manual";

export const notificationState = $state<{
	mode: NotificationMode;
	phase: Phase;
	permissionPending: boolean;
	addonDialog: AddonDialog | null;
	fastSource: FastSource | null;
	playServices: boolean | null;
}>({
	mode: "slow",
	phase: "idle",
	permissionPending: false,
	addonDialog: null,
	fastSource: null,
	playServices: null,
});

export function offersDeliveryModes(): boolean {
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

export function busy(): boolean {
	return (
		notificationState.phase !== "idle" ||
		notificationState.permissionPending
	);
}

export const notificationSettings = {
	get enabled(): boolean {
		return preferencesSnapshot().notificationsEnabled;
	},
	get mode(): NotificationMode {
		return notificationState.mode;
	},
	get phase(): Phase {
		return notificationState.phase;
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
};

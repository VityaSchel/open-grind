import { setPreferences } from "#lib/app-data/preferences.svelte.ts";
import { setNotificationsEnabled } from "./index";

export async function switchNotifications({
	enabled,
}: {
	enabled: boolean;
}): Promise<void> {
	await setNotificationsEnabled(enabled);
	await setPreferences({ notificationsEnabled: enabled });
}

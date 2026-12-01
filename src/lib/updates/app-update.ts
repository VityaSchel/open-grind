import { openExternalLink } from "#lib/platform/link-opener.ts";
import { currentPlatform } from "#lib/platform/os.ts";
import { isPlayBuild } from "#lib/platform/store.ts";
import { installedFromFdroid, updatesSelfManaged } from "./capability.svelte";
import { checkForUpdatesNow } from "./update-checks";

const DOWNLOAD_GUIDE = "https://opengrind.org/guides/download";
const PLAY_LISTING =
	"https://play.google.com/store/apps/details?id=org.opengrind";
const FDROID_LISTING = "https://f-droid.org/packages/org.opengrind/";

export type AppUpdateRoute =
	| { kind: "updater" }
	| { kind: "page"; href: string };

const UPDATER: AppUpdateRoute = { kind: "updater" };

function page(href: string): AppUpdateRoute {
	return { kind: "page", href };
}

function androidRoute(): AppUpdateRoute {
	if (isPlayBuild()) return page(PLAY_LISTING);
	if (installedFromFdroid()) return page(FDROID_LISTING);
	if (updatesSelfManaged()) return UPDATER;
	return page(`${DOWNLOAD_GUIDE}#android`);
}

export function appUpdateRoute(): AppUpdateRoute {
	switch (currentPlatform()) {
		case "android":
			return androidRoute();
		case "ios":
			return page(`${DOWNLOAD_GUIDE}#ios`);
		case "linux":
			return updatesSelfManaged()
				? UPDATER
				: page(`${DOWNLOAD_GUIDE}#linux`);
		case "macos":
			return updatesSelfManaged()
				? UPDATER
				: page(`${DOWNLOAD_GUIDE}#macos`);
		case "windows":
			return updatesSelfManaged()
				? UPDATER
				: page(`${DOWNLOAD_GUIDE}#windows`);
	}
}

export async function updateApp(): Promise<void> {
	const route = appUpdateRoute();
	switch (route.kind) {
		case "updater":
			await checkForUpdatesNow({
				selfManaged: true,
				addonAvailable: false,
			});
			return;
		case "page":
			openExternalLink(route.href);
			return;
	}
}

import { toast } from "svelte-sonner";

import { type PlainMessageKey, t } from "#lib/i18n/index.ts";
import { currentPlatform } from "#lib/platform/os.ts";
import { pushFailures } from "./error-copy";
import { followHelperNotices, type HelperNotice } from "./helper";

const noticeToasts = {
	stopped: {
		message: pushFailures.relayStoppedUnverified,
		id: "push-helper-stopped",
	},
	outdated: {
		message: pushFailures.relayStoppedOutdated,
		id: "push-helper-outdated",
	},
	damaged: { message: pushFailures.relayStopped, id: "push-helper-damaged" },
	missing: {
		message: "settings.notifications.helper.missing",
		id: "push-helper-missing",
	},
} as const satisfies Record<
	HelperNotice,
	{ message: PlainMessageKey; id: string }
>;

export function watchHelperNotices(): () => void {
	switch (currentPlatform()) {
		case "ios":
			return followHelperNotices((notice) => {
				const { message, id } = noticeToasts[notice];
				toast.error(t(message), { id });
			});
		case "android":
		case "linux":
		case "macos":
		case "windows":
			return () => {};
	}
}

import { toast } from "svelte-sonner";

import { ApiError, ProfileOutOfReachError } from "#lib/api/api-error.ts";
import { promptCopyError } from "#lib/api/error-copy.ts";
import { t } from "#lib/i18n/index.ts";
import { openExternalLink } from "#lib/platform/link-opener.ts";

const DISTANT_PROFILES_GUIDE =
	"https://opengrind.org/guides/bypasses#distant-profiles";

function isSessionGone({ kind }: ApiError): boolean {
	return kind === "SessionCleared" || kind === "NotSignedIn";
}

export function showErrorToast({
	label = t("feedback.appError.unknown"),
	error,
	onRetry,
	id,
}: {
	label?: string;
	error: unknown;
	onRetry?: () => void;
	id?: string;
}) {
	if (error instanceof ApiError && isSessionGone(error)) return;
	if (error instanceof ProfileOutOfReachError) {
		toast.error(t("feedback.apiError.outOfReach"), {
			id,
			action: {
				label: t("common.actions.learnMore"),
				onClick: () => openExternalLink(DISTANT_PROFILES_GUIDE),
			},
		});
		return;
	}
	const copyDetails = {
		label: t("common.actions.copyError"),
		onClick: () => void promptCopyError(error).catch(() => {}),
	};
	if (onRetry) {
		toast.error(label, {
			id,
			action: { label: t("common.actions.retry"), onClick: onRetry },
			cancel: copyDetails,
		});
		return;
	}
	toast.error(label, { id, action: copyDetails });
}

import { goto } from "$app/navigation";
import { toast } from "svelte-sonner";

import {
	showAccountRestriction,
	showAccountStatus,
	showAccountStatusForError,
} from "#lib/api/account-status-state.svelte.ts";
import { showErrorToast } from "#lib/api/error-toast.ts";
import {
	asAccountStatusError,
	asAppError,
	asBanned,
	blockedKindOf,
	markRequestBlocked,
	type Restriction,
} from "#lib/api/methods.ts";
import { noticeStorageBackend } from "#lib/api/storage-notice.ts";
import { clearProfileCaches } from "#lib/api/users/profiles.ts";
import { t } from "#lib/i18n/index.ts";

type AppErrorView = NonNullable<ReturnType<typeof asAppError>>;

export const companionUnavailable = "companion-unavailable";
export const companionUntrusted = "companion-untrusted";
export const companionRefused = "companion-refused";
export const companionDisabled = "companion-disabled";
const companionFailed = "companion-failed";
export const signInInProgress = "sign-in-in-progress";
export const signInFlowEnded = "sign-in-flow-ended";
export const signInTimedOut = "sign-in-timed-out";

export function untrustedCompanionMessage(): string {
	return t("auth.signIn.companion.errors.untrusted");
}

export function refusedCompanionMessage(): string {
	return t("auth.signIn.companion.errors.refused");
}

export function disabledCompanionMessage(): string {
	return t("auth.signIn.companion.errors.disabled");
}

export function reportSignInFlowFailure({
	message,
	provider,
}: {
	message: string;
	provider: string;
}): boolean {
	switch (message) {
		case signInInProgress:
			toast.error(t("auth.signIn.errors.inProgress", { provider }));
			return true;
		case signInFlowEnded:
			toast.error(t("auth.signIn.errors.flowEnded"));
			return true;
		case signInTimedOut:
			toast.error(t("auth.signIn.errors.timedOut"));
			return true;
		default:
			return false;
	}
}

const signInPageUnavailable = "sign-in-page-unavailable";

export function finishSignIn(result: {
	restriction?: Restriction | null;
}): void {
	if (showAccountRestriction(result.restriction)) return;
	clearProfileCaches();
	void noticeStorageBackend();
	void goto("/");
}

export function reportSignInFailure({
	error,
	label,
	onAuthFailure = () => false,
	onFailure = () => false,
}: {
	error: unknown;
	label?: string;
	onAuthFailure?: (message: string) => boolean;
	onFailure?: (appError: AppErrorView) => boolean;
}): void {
	console.error(error);
	const appError = asAppError(error);
	const blockedKind = blockedKindOf(appError?.kind);
	if (blockedKind && markRequestBlocked({ kind: blockedKind })) return;
	if (appError?.kind === "Auth" && typeof appError.message === "string") {
		if (appError.message === "Sign-in canceled") return;
		if (appError.message.startsWith(`${signInPageUnavailable}: `)) {
			showErrorToast({
				label: t("auth.signIn.errors.pageUnavailable"),
				error,
			});
			return;
		}
		if (appError.message === "account not registered") {
			toast.error(t("auth.signIn.errors.notRegistered"));
			return;
		}
		if (onAuthFailure(appError.message)) return;
		if (appError.message === companionFailed) {
			toast.error(
				t("auth.signIn.errors.providerFailed", { provider: "Google" }),
			);
			return;
		}
	}
	if (appError && onFailure(appError)) return;
	const ban = asBanned(error);
	if (ban) {
		showAccountStatus({ kind: "banned", info: ban });
		return;
	}
	const accountStatusError = asAccountStatusError(error);
	if (accountStatusError) {
		showAccountStatusForError(accountStatusError);
		return;
	}
	if (appError?.kind === "RateLimited") {
		toast.error(t("auth.signIn.errors.rateLimited"));
		return;
	}
	if (appError) {
		toast.error(appError.prettyMessage);
		return;
	}
	showErrorToast({ label, error });
}

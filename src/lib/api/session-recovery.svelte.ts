import { toast } from "svelte-sonner";

import { registerAccountCache } from "#lib/api/account-caches.ts";
import {
	blockedKindOf,
	callMethod,
	markRequestBlocked,
} from "#lib/api/methods.ts";
import {
	LASTING_TOAST_CLASS,
	showPersistentErrorToast,
} from "#lib/api/persistent-error-toast.ts";
import { requestBlockedAlertState } from "#lib/api/request-blocked-state.svelte.ts";
import {
	clearSessionError,
	type SessionErrorKind,
	sessionErrorState,
} from "#lib/api/session-error-state.svelte.ts";
import { t } from "#lib/i18n/index.ts";

const STALE_REPORT_MS = 60_000;

const DISMISSAL_MS = 600_000;

const TRANSPORT_TOAST_ID = "session-transport";

export type SessionErrorReport = {
	message: string;
	unauthorized: boolean;
	kind: SessionErrorKind;
	attempts: number;
	transient: boolean;
};

type PendingReport = SessionErrorReport & { at: number };

class SessionRecovery {
	#pending: PendingReport | null = null;
	#dismissedAt = new Map<SessionErrorKind, number>();

	constructor() {
		if (typeof document === "undefined") return;
		document.addEventListener("visibilitychange", () => {
			if (document.visibilityState === "visible") void this.#promote();
		});
	}

	report(report: SessionErrorReport): void {
		if (report.unauthorized || !report.transient) {
			this.#show(report);
			return;
		}
		this.#pending = { ...report, at: Date.now() };
		void this.#promote();
	}

	recover(): void {
		this.#pending = null;
		this.#dismissedAt.clear();
		toast.dismiss(TRANSPORT_TOAST_ID);
		requestBlockedAlertState.open = false;
		clearSessionError();
	}

	dismiss(): void {
		this.#dismissedAt.set(sessionErrorState.kind, Date.now());
		sessionErrorState.open = false;
	}

	async #promote(): Promise<void> {
		const pending = this.#pending;
		if (pending === null) return;

		if (document.visibilityState !== "visible") return;

		if (Date.now() - pending.at > STALE_REPORT_MS) {
			this.#pending = null;
			return;
		}

		const session = await callMethod("current_session").catch(() => null);
		if (this.#pending !== pending) return;
		if (session !== null && !session.stale) {
			this.#pending = null;
			return;
		}

		this.#pending = null;
		this.#show(pending);
	}

	#show(report: SessionErrorReport): void {
		const blocked = blockedKindOf(report.kind);
		if (blocked !== undefined) {
			if (!markRequestBlocked({ kind: blocked })) {
				toast.error(report.message, {
					id: TRANSPORT_TOAST_ID,
					duration: Number.POSITIVE_INFINITY,
					class: LASTING_TOAST_CLASS,
				});
			}
			return;
		}

		sessionErrorState.message = report.message;
		sessionErrorState.kind = report.kind;
		sessionErrorState.attempts = report.attempts;
		sessionErrorState.unauthorized = report.unauthorized;

		if (report.kind === "Http" || report.kind === "RateLimited") {
			showPersistentErrorToast({
				id: TRANSPORT_TOAST_ID,
				message: () => t("feedback.sessionRecovery.retrying"),
			});
			return;
		}

		const dismissed = this.#dismissedAt.get(report.kind);
		if (dismissed !== undefined && Date.now() - dismissed < DISMISSAL_MS) {
			return;
		}

		sessionErrorState.open = true;
	}
}

export const sessionRecovery = new SessionRecovery();

registerAccountCache({ reset: () => toast.dismiss(TRANSPORT_TOAST_ID) });

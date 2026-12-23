import {
	accountEpoch,
	isAccountEpochCurrent,
} from "#lib/api/account-caches.ts";
import { appLifecycle } from "#lib/api/app-lifecycle.svelte.ts";
import { signedInProfileId } from "#lib/api/current-session.ts";
import { awaitHomeLocation } from "#lib/entitlements/honduras-hold.ts";
import { isMobilePlatform } from "#lib/platform/os.ts";
import { ws } from "#lib/ws.svelte.ts";

const THROTTLE_MS = 2000;
const DESKTOP_LONG_ABSENCE_MS = 5 * 60 * 1000;
const RETURN_RECONNECT_MS = 60 * 1000;

export type ReconcileCause = "resume" | "reconnect" | "resync";

export type ReconcileHandler = (cause: ReconcileCause) => void | Promise<void>;

type FoldedResumeHandler = () => void | Promise<void>;

type ReconcileOptions = {
	onFoldedResume?: FoldedResumeHandler;
	landedSince?: (time: number) => boolean;
};

type Subscriber = ReconcileOptions & {
	handler: ReconcileHandler;
	resumed: Promise<unknown>;
};

class Reconciler {
	#subscribers = new Set<Subscriber>();
	#dispatched: Promise<void> = Promise.resolve();
	#lastReconcileAt = 0;
	#lastCause: ReconcileCause | null = null;
	#returnedAt: number | null = null;
	#resyncTimer: ReturnType<typeof setTimeout> | null = null;
	#hiddenAt: number | null = null;
	#firstConnect = true;

	constructor() {
		ws.onConnected(() => {
			if (this.#firstConnect) {
				this.#firstConnect = false;
				this.#returnedAt = null;
				return;
			}
			void this.#trigger("reconnect");
		}).catch((error) => console.error(error));

		ws.onEventsDropped((skipped) => {
			console.warn(`[ws] resyncing after ${skipped} dropped events`);
			this.#scheduleResync();
		}).catch((error) => console.error(error));

		ws.onEventRejected((eventType) => {
			console.warn(`[ws] resyncing after rejecting a ${eventType} event`);
			this.#scheduleResync();
		});

		if (typeof document !== "undefined") {
			document.addEventListener("visibilitychange", () => {
				if (document.visibilityState === "hidden") {
					this.#hiddenAt = Date.now();
					this.#returnedAt = null;
					return;
				}
				if (this.#hiddenAt === null) return;
				const awayMs = Date.now() - this.#hiddenAt;
				this.#hiddenAt = null;
				if (!isMobilePlatform() && awayMs < DESKTOP_LONG_ABSENCE_MS)
					return;
				void appLifecycle
					.activate()
					.then(() => this.#trigger("resume"));
			});
		}
	}

	subscribe(
		handler: ReconcileHandler,
		options: ReconcileOptions = {},
	): () => void {
		const subscriber: Subscriber = {
			...options,
			handler,
			resumed: Promise.resolve(),
		};
		this.#subscribers.add(subscriber);
		return () => {
			this.#subscribers.delete(subscriber);
		};
	}

	#scheduleResync(): void {
		if (this.#resyncTimer !== null) return;
		const elapsed = Date.now() - this.#lastReconcileAt;
		const wait = Math.max(THROTTLE_MS - elapsed, 0);
		this.#resyncTimer = setTimeout(() => {
			this.#resyncTimer = null;
			void this.#trigger("resync");
		}, wait);
	}

	async #trigger(cause: ReconcileCause): Promise<void> {
		const now = Date.now();
		const returnedAt =
			cause === "reconnect" ? this.#takeRecentReturn({ now }) : null;
		const throttled = now - this.#lastReconcileAt < THROTTLE_MS;
		if (throttled && returnedAt !== null) {
			await this.#dispatched;
			await this.#run({
				handlers: this.#refreshes({ cause, returnedAt }),
			});
			return;
		}
		const folded =
			throttled && cause === "resume" && this.#lastCause !== "resume";
		if (throttled && !folded) return;
		this.#lastCause = cause;
		if (folded) {
			await this.#dispatched;
			await this.#run({
				handlers: [...this.#subscribers].map(
					({ onFoldedResume }) =>
						() =>
							onFoldedResume?.(),
				),
			});
			return;
		}
		this.#lastReconcileAt = now;
		if (cause === "resume") this.#returnedAt = now;
		let markDispatched!: () => void;
		this.#dispatched = new Promise((resolve) => {
			markDispatched = () => resolve();
		});
		await this.#run({
			handlers: this.#refreshes({ cause, returnedAt }),
			onDispatch: markDispatched,
		});
	}

	#refreshes({
		cause,
		returnedAt,
	}: {
		cause: ReconcileCause;
		returnedAt: number | null;
	}): (() => Promise<void>)[] {
		return [...this.#subscribers].map(
			(subscriber) => () =>
				this.#refresh({ subscriber, cause, returnedAt }),
		);
	}

	#takeRecentReturn({ now }: { now: number }): number | null {
		const returnedAt = this.#returnedAt;
		this.#returnedAt = null;
		return returnedAt !== null && now - returnedAt < RETURN_RECONNECT_MS
			? returnedAt
			: null;
	}

	async #refresh({
		subscriber,
		cause,
		returnedAt,
	}: {
		subscriber: Subscriber;
		cause: ReconcileCause;
		returnedAt: number | null;
	}): Promise<void> {
		const { handler, landedSince } = subscriber;
		if (returnedAt !== null && landedSince) {
			const epoch = accountEpoch();
			await subscriber.resumed;
			if (!isAccountEpochCurrent(epoch) || landedSince(returnedAt))
				return;
		}
		const refreshing = Promise.resolve(handler(cause));
		if (cause === "resume")
			subscriber.resumed = refreshing.catch(() => undefined);
		await refreshing;
	}

	async #run({
		handlers,
		onDispatch,
	}: {
		handlers: FoldedResumeHandler[];
		onDispatch?: () => void;
	}): Promise<void> {
		const running = await this.#dispatch(handlers).finally(() =>
			onDispatch?.(),
		);
		await Promise.all(running);
	}

	async #dispatch(handlers: FoldedResumeHandler[]): Promise<Promise<void>[]> {
		await awaitHomeLocation();
		const profileId = await signedInProfileId().catch(() => null);
		if (profileId === null) return [];
		return handlers.map(async (run) => {
			try {
				await run();
			} catch (error) {
				console.error("Reconcile handler failed", error);
			}
		});
	}
}

export const reconciler = new Reconciler();

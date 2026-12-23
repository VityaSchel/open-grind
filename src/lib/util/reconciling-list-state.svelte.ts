import { untrack } from "svelte";

import { showErrorToast } from "#lib/api/error-toast.ts";
import { showsOnReturn, staysOnline } from "#lib/presence/presence-gate.ts";
import { Generation } from "#lib/util/generation.ts";
import { reconciler } from "#lib/util/reconcile.ts";

export abstract class ReconcilingListState<TItem, TSnapshot, TKey = number> {
	loading = $state(true);
	refreshing = $state(false);
	refreshFailed = $state(false);
	error: Error | null = $state(null);
	visibleCount = $state(0);
	scrollY = 0;

	readonly #pageSize: number;
	readonly #refreshErrorLabel: () => string;
	readonly #marksOnline: boolean;
	#attempted = false;
	#loaded = false;
	#stale = false;
	#shownFrom = 0;
	#destroyed = false;
	#unsubscribeReconcile: (() => void) | null = null;
	#unlisten: Promise<() => void> | null = null;
	#buffer: TItem[] | null = null;
	#generation = new Generation();
	#hardLoads = new Generation();
	#attachedViews = 0;
	#refreshRequestedSinceFetchStart = false;

	constructor({
		pageSize,
		refreshErrorLabel,
		marksOnline = false,
	}: {
		pageSize: number;
		refreshErrorLabel: () => string;
		marksOnline?: boolean;
	}) {
		this.#pageSize = pageSize;
		this.#refreshErrorLabel = refreshErrorLabel;
		this.#marksOnline = marksOnline;
		this.visibleCount = pageSize;
	}

	// A subclass calls this last: its fields exist only after super() returns.
	protected start(): void {
		if (!this.#marksOnline || untrack(staysOnline)) void this.#hardLoad();
		else this.#stale = true;
		this.#unsubscribeReconcile = reconciler.subscribe(
			(cause) => this.refreshOrDefer({ attended: cause === "resume" }),
			{
				onFoldedResume: () => this.#catchUpOnResume(),
				landedSince: (time) => this.#landedSince(time),
			},
		);
		this.#unlisten = this.subscribeEvents();
	}

	async refreshOrDefer({ attended }: { attended: boolean }): Promise<void> {
		if (
			!this.#marksOnline ||
			staysOnline() ||
			(attended && (await showsOnReturn({ viewActive: this.viewActive })))
		)
			return this.refresh({ automatic: true });
		this.#stale = true;
	}

	attachView(): () => void {
		this.#attachedViews += 1;
		untrack(() => {
			if (!this.#loaded) this.load();
			else if (this.#stale) void this.refresh({ automatic: true });
		});
		let attached = true;
		return () => {
			if (!attached) return;
			attached = false;
			this.#attachedViews -= 1;
		};
	}

	#landedSince(time: number): boolean {
		return (
			this.#unlisten === null &&
			staysOnline() &&
			!this.refreshFailed &&
			this.#shownFrom >= time
		);
	}

	#catchUpOnResume(): Promise<void> {
		return this.#stale
			? this.refreshOrDefer({ attended: true })
			: Promise.resolve();
	}

	get hasMore(): boolean {
		return this.visibleCount < this.length;
	}

	get viewActive(): boolean {
		return this.#attachedViews > 0;
	}

	loadMore(): void {
		if (!this.hasMore) return;
		this.visibleCount += this.#pageSize;
	}

	load(): void {
		if (
			this.#attempted &&
			(this.#loaded || this.loading || this.refreshing)
		)
			return;
		this.retry();
	}

	retry(): void {
		void this.#hardLoad();
	}

	async refresh({ automatic = false } = {}): Promise<void> {
		if (this.#destroyed) return;
		if (!this.#attempted) return this.#hardLoad();
		if (this.refreshing || this.loading) {
			this.#refreshRequestedSinceFetchStart = true;
			return;
		}
		this.refreshing = true;
		this.refreshFailed = false;
		try {
			await this.#replaceFromServer();
		} catch (error) {
			console.error(error);
			this.refreshFailed = true;
			if (automatic) return;
			showErrorToast({
				label: this.#refreshErrorLabel(),
				error,
				onRetry: () => void this.refresh(),
			});
		} finally {
			this.refreshing = false;
			this.#runRequestedRefresh();
		}
	}

	destroy(): void {
		if (this.#destroyed) return;
		this.#destroyed = true;
		this.#unsubscribeReconcile?.();
		this.#unlisten
			?.then((unlisten) => unlisten())
			.catch((error) => console.error(error));
	}

	protected upsert(item: TItem): void {
		if (this.#destroyed) return;
		this.#buffer?.push(item);
		this.applyUpsert(item);
	}

	async #hardLoad(): Promise<void> {
		const hardLoad = this.#hardLoads.next();
		this.#attempted = true;
		this.#shownFrom = 0;
		this.loading = true;
		this.error = null;
		try {
			await this.#replaceFromServer();
		} catch (error) {
			this.error =
				error instanceof Error ? error : new Error(String(error));
		} finally {
			if (!this.#hardLoads.isStale(hardLoad)) {
				this.loading = false;
				this.#runRequestedRefresh();
			}
		}
	}

	#runRequestedRefresh(): void {
		if (!this.#refreshRequestedSinceFetchStart) return;
		this.#refreshRequestedSinceFetchStart = false;
		void this.refresh({ automatic: true });
	}

	async #replaceFromServer(): Promise<void> {
		if (this.#destroyed) return;
		const generation = this.#generation.next();
		const startedAt = Date.now();
		this.#refreshRequestedSinceFetchStart = false;
		this.#stale = false;
		const buffer: TItem[] = [];
		this.#buffer = buffer;
		try {
			const snapshot = await this.fetch();
			if (this.#superseded(generation)) return;
			const covered = this.applySnapshotReturningCoveredKeys(snapshot);
			for (const item of buffer) {
				if (!covered.has(this.keyOf(item))) this.applyUpsert(item);
			}
			this.#loaded = true;
			this.#shownFrom = startedAt;
			this.error = null;
		} catch (error) {
			if (this.#superseded(generation)) return;
			throw error;
		} finally {
			if (this.#buffer === buffer) this.#buffer = null;
		}
	}

	#superseded(generation: number): boolean {
		return this.#destroyed || this.#generation.isStale(generation);
	}

	protected abstract get length(): number;
	protected abstract fetch(): Promise<TSnapshot>;
	protected abstract applySnapshotReturningCoveredKeys(
		snapshot: TSnapshot,
	): Set<TKey>;
	protected abstract applyUpsert(item: TItem): void;
	protected abstract keyOf(item: TItem): TKey;
	protected abstract subscribeEvents(): Promise<() => void> | null;
}

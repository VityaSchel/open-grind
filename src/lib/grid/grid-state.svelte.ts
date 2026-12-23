import { untrack } from "svelte";
import type z from "zod";

import { registerAccountCache } from "#lib/api/account-caches.ts";
import { showErrorToast } from "#lib/api/error-toast.ts";
import {
	genderFilterFlag,
	refreshFeatureFlags,
} from "#lib/api/feature-flags-state.svelte.ts";
import { onProfileViewabilityChange } from "#lib/api/users/profile-viewability.ts";
import { onProfileEdit } from "#lib/api/users/profiles.ts";
import {
	preferencesSnapshot,
	setPreferences,
} from "#lib/app-data/preferences.svelte.ts";
import { t } from "#lib/i18n/index.ts";
import { autoLocation } from "#lib/location/auto-location.ts";
import { showsOnReturn, staysOnline } from "#lib/presence/presence-gate.ts";
import {
	pushDeeplinkAhead,
	untilPushDeeplinkOpened,
} from "#lib/push/opening-deeplink.ts";
import { Generation } from "#lib/util/generation.ts";
import { reconciler } from "#lib/util/reconcile.ts";
import { SentinelPaging } from "#lib/util/sentinel-paging.svelte.ts";
import type { cascadeV4QuerySchema } from "#lib/model/browse/grid/cascade/query/v4.ts";
import type { RovingKey } from "#lib/util/roving-focus-state.svelte.ts";
import {
	getCachedProfile,
	getGrid,
	type GridProfile,
	patchCachedProfile,
	resolveLazyProfile,
	setCachedProfile,
} from "./grid";
import { dedupeGridProfiles, indexProfilesById } from "./grid-profiles";
import { buildCascadeQuery } from "./grid-query";
import { GridSearchFiltersState } from "./grid-search-filters-state.svelte";

const PUSH_DEEPLINK_WAIT_MS = 5000;

class GridState {
	filters = new GridSearchFiltersState({ onQueryChange: () => this.retry() });
	items: GridProfile[] = $state.raw([]);
	readonly profiles: GridProfile[] = $derived(dedupeGridProfiles(this.items));
	nextPage: number | null = $state(0);
	readonly paging = new SentinelPaging({
		loadPage: (page) => this.#loadPage(page),
		cursor: () => this.nextPage || null,
	});
	loading = $state(false);
	refreshing = $state(false);
	refreshFailed = $state(false);
	error: Error | null = $state(null);
	viewActive = false;

	get errorMessage(): string | null {
		return this.error?.message ?? null;
	}
	currentQuery: z.infer<typeof cascadeV4QuerySchema> | null = null;
	scrollY = 0;
	revealProfileId: number | null = null;
	keyboardStop: RovingKey | null = null;

	#geohash: string | null = null;
	#retargeted: string | null = null;
	#stale = false;
	#shownFrom = 0;
	#resolvingIds = new Set<number>();
	#firstPageIds = new Set<number>();
	#generation = new Generation();
	#startOverListeners = new Set<() => void>();
	#indexById = $derived(indexProfilesById(this.profiles));

	indexInProfiles(profileId: number): number {
		return this.#indexById.get(profileId) ?? -1;
	}

	profileById(profileId: number): GridProfile | null {
		return this.profiles[this.indexInProfiles(profileId)] ?? null;
	}

	consumeReveal(): number | null {
		const profileId = this.revealProfileId;
		this.revealProfileId = null;
		return profileId;
	}

	setFavorite({
		profileId,
		isFavorite,
	}: {
		profileId: number;
		isFavorite: boolean;
	}): void {
		patchCachedProfile({ id: profileId, patch: { isFavorite } });
		if (this.profileById(profileId)?.type !== "rendered") return;
		this.items = this.items.map((item) =>
			item.id === profileId && item.type === "rendered"
				? { ...item, isFavorite }
				: item,
		);
	}

	removeProfile(profileId: number): void {
		if (this.indexInProfiles(profileId) === -1) return;
		this.items = this.items.filter((item) => item.id !== profileId);
	}

	onStartOver(listener: () => void): () => void {
		this.#startOverListeners.add(listener);
		return () => {
			this.#startOverListeners.delete(listener);
		};
	}

	load(geohash: string): void {
		if (untrack(() => this.#retargeted === geohash)) return;
		if (untrack(() => this.#geohash === geohash && this.items.length > 0))
			return;
		this.#geohash = geohash;
		if (untrack(staysOnline)) {
			this.#startOver(geohash);
			return;
		}
		this.loading = true;
		void this.#startOverUnlessOpeningPush(geohash);
	}

	async #startOverUnlessOpeningPush(geohash: string): Promise<void> {
		const generation = this.#generation.next();
		const ahead = await pushDeeplinkAhead();
		if (ahead) await untilPushDeeplinkOpened({ ms: PUSH_DEEPLINK_WAIT_MS });
		if (this.#generation.isStale(generation) || this.#geohash !== geohash)
			return;
		if (!ahead || this.viewActive) this.#startOver(geohash);
		else this.loading = false;
	}

	retry(): void {
		if (!this.#geohash) return;
		this.#startOver(this.#geohash);
	}

	#startOver(geohash: string): void {
		this.#reset();
		this.scrollY = 0;
		untrack(() => {
			for (const listener of this.#startOverListeners) listener();
		});
		void this.#fetchProfiles(geohash);
	}

	async refreshOrDefer({ attended }: { attended: boolean }): Promise<void> {
		if (
			staysOnline() ||
			(attended && (await showsOnReturn({ viewActive: this.viewActive })))
		)
			return this.refresh({ automatic: true });
		this.#stale = true;
	}

	catchUpOnResume(): Promise<void> {
		return this.#stale
			? this.refreshOrDefer({ attended: true })
			: Promise.resolve();
	}

	landedSince(time: number): boolean {
		return (
			staysOnline() &&
			!this.refreshFailed &&
			this.paging.failure === null &&
			this.#shownFrom >= time
		);
	}

	attachView(): () => void {
		this.viewActive = true;
		untrack(() => {
			if (this.#stale && !this.loading)
				void this.refresh({ automatic: true });
		});
		return () => {
			this.viewActive = false;
		};
	}

	async refresh({
		background = false,
		automatic = background,
		keepLoadedPages = true,
	}: {
		background?: boolean;
		automatic?: boolean;
		keepLoadedPages?: boolean;
	} = {}): Promise<void> {
		const geohash = this.#geohash ?? preferencesSnapshot().geohash;
		if (!geohash || this.refreshing) return;
		this.#geohash = geohash;
		this.refreshing = true;
		this.refreshFailed = false;
		try {
			await this.#fetchProfiles(geohash, {
				silent: true,
				background,
				automatic,
				sampleLocation: !background || this.viewActive,
				keepLoadedPages,
			});
		} finally {
			this.refreshing = false;
		}
	}

	#reset(): void {
		this.items = [];
		this.#shownFrom = 0;
		this.nextPage = 0;
		this.loading = true;
		this.error = null;
		this.currentQuery = null;
		this.revealProfileId = null;
		this.keyboardStop = null;
		this.#resolvingIds.clear();
		this.#firstPageIds.clear();
	}

	reset(): void {
		this.#generation.next();
		this.#reset();
		this.#stale = false;
		this.loading = false;
		this.refreshing = false;
		this.refreshFailed = false;
		this.scrollY = 0;
		this.#geohash = null;
		this.#retargeted = null;
		this.filters.reset();
	}

	async #loadPage(page: number): Promise<void> {
		const generation = this.#generation.current;
		const query = this.currentQuery;
		if (query === null) return;
		const isCurrent = () =>
			!this.#generation.isStale(generation) &&
			query === this.currentQuery;
		const result = await getGrid({ ...query, pageNumber: page }).catch(
			(error: unknown) => {
				if (isCurrent()) throw error;
				return null;
			},
		);
		if (result === null || !isCurrent()) return;
		const loadedIds = new Set(this.items.map((item) => item.id));
		this.items = [
			...this.items,
			...result.items.filter((item) => !loadedIds.has(item.id)),
		];
		this.nextPage = result.nextPage;
	}

	async resolveProfile(id: number): Promise<void> {
		if (this.#resolvingIds.has(id)) return;
		this.#resolvingIds.add(id);
		const generation = this.#generation.current;
		try {
			const item = this.items.find((i) => i.id === id);
			if (!item || item.type !== "lazy") return;

			const cached = getCachedProfile(id);
			if (cached) {
				const idx = this.items.findIndex((i) => i.id === id);
				if (idx !== -1) this.items = this.items.with(idx, cached);
				return;
			}

			const resolved = await resolveLazyProfile(item);
			if (this.#generation.isStale(generation)) return;
			const idx = this.items.findIndex((i) => i.id === id);
			if (idx === -1) return;
			if (resolved) {
				setCachedProfile(resolved);
				this.items = this.items.with(idx, resolved);
			} else {
				this.removeProfile(id);
			}
		} catch (error) {
			console.error(id, error);
			showErrorToast({
				label: t("browse.grid.errors.loadProfileFailed"),
				error,
			});
		} finally {
			this.#resolvingIds.delete(id);
		}
	}

	async #withLiveLocation(
		geohash: string,
		generation: number,
		background: boolean,
	): Promise<string> {
		const resolved = await autoLocation.resolveGeohash(geohash, {
			background,
		});
		if (this.#generation.isStale(generation) || resolved === geohash)
			return geohash;
		this.#geohash = resolved;
		this.#retargeted = resolved;
		setPreferences({ geohash: resolved }).catch((error: unknown) =>
			console.error(error),
		);
		return resolved;
	}

	async #fetchProfiles(
		requestedGeohash: string,
		opts?: {
			silent?: boolean;
			background?: boolean;
			automatic?: boolean;
			sampleLocation?: boolean;
			keepLoadedPages?: boolean;
		},
	): Promise<void> {
		const generation = this.#generation.next();
		const startedAt = Date.now();
		this.#retargeted = null;
		this.#stale = false;
		try {
			await this.filters.ready;
			if (this.#generation.isStale(generation)) return;
			const [geohash] = await Promise.all([
				(opts?.sampleLocation ?? true)
					? this.#withLiveLocation(
							requestedGeohash,
							generation,
							opts?.background ?? false,
						)
					: requestedGeohash,
				this.filters.resolveTagKeys(),
				refreshFeatureFlags(),
			]);
			if (this.#generation.isStale(generation)) return;
			const query = buildCascadeQuery({
				geohash,
				filters: this.filters.value,
				genderFilterFlag: genderFilterFlag(),
			});
			const result = await getGrid(query);
			if (this.#generation.isStale(generation)) return;
			this.currentQuery = query;
			this.#resolvingIds.clear();
			const firstPageIds = new Set(result.items.map((item) => item.id));
			const laterPages =
				opts?.keepLoadedPages && geohash === requestedGeohash
					? this.items.filter(
							(item) =>
								!this.#firstPageIds.has(item.id) &&
								!firstPageIds.has(item.id),
						)
					: [];
			this.#firstPageIds = firstPageIds;
			this.items = [...result.items, ...laterPages];
			if (laterPages.length === 0) this.nextPage = result.nextPage;
			this.paging.rearm();
			this.#shownFrom = startedAt;
			this.error = null;
			this.loading = false;
		} catch (err) {
			if (this.#generation.isStale(generation)) return;
			console.error(err);
			this.loading = false;
			if (this.refreshing) this.refreshFailed = true;
			if (opts?.automatic) return;
			if (opts?.silent) {
				showErrorToast({
					label: t("browse.grid.errors.refreshFailed"),
					error: err,
					onRetry: () =>
						void this.refresh({
							keepLoadedPages: opts.keepLoadedPages,
						}),
				});
				return;
			}
			this.error =
				err instanceof Error
					? err
					: new Error("Failed to fetch profiles", { cause: err });
		}
	}
}

export const gridState = new GridState();

registerAccountCache({ reset: () => gridState.reset() });
reconciler.subscribe(
	(cause) => gridState.refreshOrDefer({ attended: cause === "resume" }),
	{
		onFoldedResume: () => gridState.catchUpOnResume(),
		landedSince: (time) => gridState.landedSince(time),
	},
);
onProfileEdit(({ profileId, patch }) => {
	if (patch.isFavorite === undefined) return;
	gridState.setFavorite({ profileId, isFavorite: patch.isFavorite });
});
onProfileViewabilityChange(({ profileId, viewable }) => {
	if (viewable) void gridState.refreshOrDefer({ attended: false });
	else gridState.removeProfile(profileId);
});

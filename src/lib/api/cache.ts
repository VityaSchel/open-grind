import {
	accountEpoch,
	isAccountEpochCurrent,
	registerAccountCache,
} from "#lib/api/account-caches.ts";
import { getCatalogLocale } from "#lib/i18n/index.ts";
import { now } from "#lib/util/clock.ts";
import { Generation } from "#lib/util/generation.ts";

type CacheOptions = { ttlMs?: number };

type CachedValue = NonNullable<unknown>;

export class TtlCache<K, V extends CachedValue> {
	#entries = new Map<K, { value: V; storedAt: number }>();
	#ttlMs: number;
	protected generation = new Generation();

	constructor({ ttlMs = Number.POSITIVE_INFINITY }: CacheOptions = {}) {
		this.#ttlMs = ttlMs;
		registerAccountCache({ reset: () => this.clear() });
	}

	get(key: K): V | null {
		const entry = this.#entries.get(key);
		if (!entry) return null;
		if (now() - entry.storedAt >= this.#ttlMs) {
			this.#entries.delete(key);
			return null;
		}
		return entry.value;
	}

	set(key: K, value: V): void {
		this.#entries.set(key, { value, storedAt: now() });
	}

	update(key: K, patch: (value: V) => V): void {
		const entry = this.#entries.get(key);
		if (entry) this.set(key, patch(entry.value));
	}

	delete(key: K): void {
		this.#entries.delete(key);
		this.generation.next();
	}

	clear(): void {
		this.generation.next();
		this.#entries.clear();
	}
}

export class FetchCache<K, V extends CachedValue> extends TtlCache<K, V> {
	#inFlight = new Map<K, Promise<V>>();
	#fetch: (key: K) => Promise<V>;

	constructor(fetch: (key: K) => Promise<V>, options?: CacheOptions) {
		super(options);
		this.#fetch = fetch;
	}

	async fetch(key: K): Promise<V> {
		const cached = this.get(key);
		if (cached !== null) return cached;
		return await this.refetch(key);
	}

	async refetch(key: K): Promise<V> {
		const pending = this.#inFlight.get(key);
		if (pending) return pending;
		const epoch = accountEpoch();
		const generation = this.generation.current;
		const request: Promise<V> = this.#fetch(key)
			.then((value) => {
				if (
					isAccountEpochCurrent(epoch) &&
					!this.generation.isStale(generation)
				)
					this.set(key, value);
				return value;
			})
			.finally(() => {
				if (this.#inFlight.get(key) === request)
					this.#inFlight.delete(key);
			});
		this.#inFlight.set(key, request);
		return await request;
	}

	override delete(key: K): void {
		super.delete(key);
		this.#inFlight.delete(key);
	}

	override clear(): void {
		super.clear();
		this.#inFlight.clear();
	}
}

export function cachedFetch<V extends CachedValue>(
	fetch: () => Promise<V>,
	options?: CacheOptions,
): () => Promise<V> {
	const cache = new FetchCache<null, V>(fetch, options);
	return () => cache.fetch(null);
}

export function cachedFetchPerLanguage<V extends CachedValue>(
	fetch: () => Promise<V>,
): () => Promise<V> {
	const cache = new FetchCache<string, V>(fetch);
	return () => cache.fetch(getCatalogLocale());
}

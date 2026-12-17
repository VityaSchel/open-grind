import {
	ApiError,
	httpStatusOf,
	ProfileOutOfReachError,
} from "#lib/api/api-error.ts";
import { FetchCache } from "#lib/api/cache.ts";
import { errorUrnFromBody } from "#lib/api/error-urn.ts";
import { getProfile, refreshProfile } from "#lib/api/users/profiles.ts";
import { preferencesSnapshot } from "#lib/app-data/preferences.svelte.ts";
import { isFilterableGenderId } from "#lib/model/browse/grid/filters.ts";
import type { Profile } from "#lib/model/users/profiles.ts";
import { loadCascade } from "./grid.ts";

const RETRY_LOCKED_AFTER_MS = 5 * 60_000;

// Favorites over HTTP are refused with an empty body, messages over the websocket with an unauthorized action
function isOutOfReachRefusal(error: unknown): error is ApiError {
	if (!(error instanceof ApiError) || httpStatusOf(error) !== 403)
		return false;
	const body = error.response?.body.trim() ?? "";
	return (
		["", "{}"].includes(body) ||
		errorUrnFromBody(body) === "urn:gr:err:unauthorized_action"
	);
}

// A free account may only act on people Grindr's grid has returned in full: the nearest 84 or so who match
// the age and gender filters. The other filters narrow that set without adding anyone to it (#612).
function unlockingFilters({ age, genders }: Profile) {
	const exactAge = age ? { ageMin: age, ageMax: age } : {};
	const filterable = genders?.filter(isFilterableGenderId) ?? [];
	return filterable.length > 0
		? [{ ...exactAge, genders: filterable }, exactAge]
		: [exactAge];
}

const unlocks = new FetchCache<string, { unlocked: boolean }>(
	async (key) => {
		const [geohash, profileId] = key.split(":");
		const id = Number(profileId);
		for (const filters of unlockingFilters(await getProfile(id))) {
			const { items, nextPage } = await loadCascade({
				nearbyGeoHash: geohash!,
				...filters,
			});
			const found = items.find(
				(item) =>
					(item.type === "full_profile_v1" ||
						item.type === "partial_profile_v1") &&
					item.data.profileId === id,
			);
			if (found?.type === "full_profile_v1") return { unlocked: true };
			const tooFar = found !== undefined || nextPage !== null;
			if (tooFar) break;
		}
		return { unlocked: false };
	},
	{ ttlMs: RETRY_LOCKED_AFTER_MS },
);

export async function unlockProfile(profileId: number): Promise<boolean> {
	const { geohash } = preferencesSnapshot();
	if (!geohash) return false;
	const key = `${geohash}:${profileId}`;
	const { unlocked } = await unlocks.fetch(key);
	// Grindr can lock the profile again later, so only a failed try is worth remembering
	if (unlocked) unlocks.delete(key);
	return unlocked;
}

export async function getUnlockedProfile(
	profileId: number,
): Promise<Profile | null> {
	return (await unlockProfile(profileId)) ? refreshProfile(profileId) : null;
}

export async function reachingProfile<T>({
	profileId,
	request,
}: {
	profileId: number;
	request: () => Promise<T>;
}): Promise<T> {
	try {
		return await request();
	} catch (error) {
		if (!isOutOfReachRefusal(error)) throw error;
		const unlocked = await unlockProfile(profileId).catch(
			(unlockError: unknown) => {
				console.error(unlockError);
				throw error;
			},
		);
		if (!unlocked) throw new ProfileOutOfReachError(error);
	}
	try {
		return await request();
	} catch (error) {
		throw isOutOfReachRefusal(error)
			? new ProfileOutOfReachError(error)
			: error;
	}
}

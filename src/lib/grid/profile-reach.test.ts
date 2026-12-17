import { beforeEach, describe, expect, it, vi } from "vitest";

const {
	loadCascadeMock,
	getProfileMock,
	refreshProfileMock,
	preferencesSnapshotMock,
} = vi.hoisted(() => ({
	loadCascadeMock: vi.fn(),
	getProfileMock: vi.fn(),
	refreshProfileMock: vi.fn(),
	preferencesSnapshotMock: vi.fn(),
}));

vi.mock("./grid.ts", () => ({ loadCascade: loadCascadeMock }));
vi.mock("#lib/api/users/profiles.ts", () => ({
	getProfile: getProfileMock,
	refreshProfile: refreshProfileMock,
}));
vi.mock("#lib/app-data/preferences.svelte.ts", () => ({
	preferencesSnapshot: preferencesSnapshotMock,
}));

import { clearAccountCaches } from "#lib/api/account-caches.ts";
import { ApiError, ProfileOutOfReachError } from "#lib/api/api-error.ts";
import { GENDER_ASK_ME } from "#lib/model/browse/grid/filters.ts";
import { getUnlockedProfile, reachingProfile } from "./profile-reach";

const PROFILE_ID = 100001;
const GEOHASH = "u33dc0cpke7v";

const item = (type: string, profileId = PROFILE_ID) => ({
	type,
	data: { profileId },
});
const full = { items: [item("full_profile_v1")], nextPage: null };
const locked = { items: [item("partial_profile_v1")], nextPage: null };
const missing = { items: [item("full_profile_v1", 100002)], nextPage: null };

const refusal = ({ status = 403, body = "" } = {}) =>
	new ApiError({
		message: `API request failed with status ${status}`,
		request: { method: "POST", path: "/v3/me/favorites/100001" },
		response: { status, body },
	});

const act = (request: () => Promise<unknown>) =>
	reachingProfile({ profileId: PROFILE_ID, request });

const askedFor = () =>
	loadCascadeMock.mock.calls.map(([query]) => query as unknown);

beforeEach(() => {
	vi.resetAllMocks();
	clearAccountCaches();
	preferencesSnapshotMock.mockReturnValue({ geohash: GEOHASH });
	getProfileMock.mockResolvedValue({ age: 31, genders: [1] });
	vi.spyOn(console, "error").mockImplementation(() => {});
});

describe("reaching a profile", () => {
	it("loads no grid when the request goes through", async () => {
		await expect(act(() => Promise.resolve("sent"))).resolves.toBe("sent");
		expect(loadCascadeMock).not.toHaveBeenCalled();
	});

	it("loads the grid of the person's age and gender, then tries again", async () => {
		loadCascadeMock.mockResolvedValue(full);
		const request = vi
			.fn<() => Promise<string>>()
			.mockRejectedValueOnce(refusal())
			.mockResolvedValue("sent");

		await expect(act(request)).resolves.toBe("sent");

		expect(request).toHaveBeenCalledTimes(2);
		expect(askedFor()).toEqual([
			{ nearbyGeoHash: GEOHASH, ageMin: 31, ageMax: 31, genders: [1] },
		]);
	});

	it.each([
		"{}",
		JSON.stringify({
			status: 403,
			title: "Action not permitted",
			traceId: "6b0f3c2a000000004d6e1f2a3b4c5d6e",
			type: "urn:gr:err:unauthorized_action",
		}),
	])("treats a refusal over the websocket the same way: %s", async (body) => {
		loadCascadeMock.mockResolvedValue(full);
		const request = vi
			.fn<() => Promise<string>>()
			.mockRejectedValueOnce(refusal({ body }))
			.mockResolvedValue("sent");

		await expect(act(request)).resolves.toBe("sent");
	});

	it("reports a message the websocket refuses as out of reach when the grid cannot unlock it", async () => {
		loadCascadeMock.mockResolvedValue(locked);
		const error = refusal({
			body: '{"status":403,"type":"urn:gr:err:unauthorized_action"}',
		});
		await expect(act(() => Promise.reject(error))).rejects.toBeInstanceOf(
			ProfileOutOfReachError,
		);
	});

	it.each([
		refusal({ status: 500 }),
		refusal({ body: '{"type":"urn:gr:err:entitlement_limit"}' }),
		new Error("offline"),
	])("passes on any other failure untouched", async (error) => {
		await expect(act(() => Promise.reject(error))).rejects.toBe(error);
		expect(loadCascadeMock).not.toHaveBeenCalled();
	});

	it("falls back to the age alone when the gender filter misses the person", async () => {
		loadCascadeMock
			.mockResolvedValueOnce(missing)
			.mockResolvedValueOnce(full);
		await getUnlockedProfile(PROFILE_ID);
		expect(askedFor()).toEqual([
			{ nearbyGeoHash: GEOHASH, ageMin: 31, ageMax: 31, genders: [1] },
			{ nearbyGeoHash: GEOHASH, ageMin: 31, ageMax: 31 },
		]);
		expect(refreshProfileMock).toHaveBeenCalledExactlyOnceWith(PROFILE_ID);
	});

	it.each([locked, { ...missing, nextPage: 2 }])(
		"does not widen the grid for someone who is too far away",
		async (response) => {
			loadCascadeMock.mockResolvedValue(response);
			await expect(getUnlockedProfile(PROFILE_ID)).resolves.toBeNull();
			expect(loadCascadeMock).toHaveBeenCalledOnce();
			expect(refreshProfileMock).not.toHaveBeenCalled();
		},
	);

	it("asks for nobody's age when the person hides theirs", async () => {
		getProfileMock.mockResolvedValue({ age: null, genders: [1] });
		loadCascadeMock.mockResolvedValue(locked);
		await getUnlockedProfile(PROFILE_ID);
		expect(askedFor()).toEqual([{ nearbyGeoHash: GEOHASH, genders: [1] }]);
	});

	it("leaves out a gender the grid cannot filter by", async () => {
		getProfileMock.mockResolvedValue({ age: 31, genders: [GENDER_ASK_ME] });
		loadCascadeMock.mockResolvedValue(full);
		await getUnlockedProfile(PROFILE_ID);
		expect(askedFor()).toEqual([
			{ nearbyGeoHash: GEOHASH, ageMin: 31, ageMax: 31 },
		]);
	});

	it("reports someone out of reach once and loads no more grids for a while", async () => {
		loadCascadeMock.mockResolvedValue(locked);
		const request = vi.fn().mockRejectedValue(refusal());

		await expect(act(request)).rejects.toBeInstanceOf(
			ProfileOutOfReachError,
		);
		await expect(act(request)).rejects.toBeInstanceOf(
			ProfileOutOfReachError,
		);

		expect(request).toHaveBeenCalledTimes(2);
		expect(loadCascadeMock).toHaveBeenCalledOnce();
	});

	it("unlocks again when Grindr locks the profile later", async () => {
		loadCascadeMock.mockResolvedValue(full);
		await getUnlockedProfile(PROFILE_ID);
		await getUnlockedProfile(PROFILE_ID);
		expect(loadCascadeMock).toHaveBeenCalledTimes(2);
	});

	it("keeps Grindr's answer when the grid cannot be loaded", async () => {
		loadCascadeMock.mockRejectedValue(new Error("offline"));
		const error = refusal();
		await expect(act(() => Promise.reject(error))).rejects.toBe(error);
	});

	it("does nothing without a location", async () => {
		preferencesSnapshotMock.mockReturnValue({ geohash: null });
		await expect(getUnlockedProfile(PROFILE_ID)).resolves.toBeNull();
		expect(loadCascadeMock).not.toHaveBeenCalled();
	});
});

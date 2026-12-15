import { beforeEach, describe, expect, it, vi } from "vitest";

const { getProfileMock, getUnlockedProfileMock, staysOnlineMock } = vi.hoisted(
	() => ({
		getProfileMock: vi.fn(),
		getUnlockedProfileMock: vi.fn(),
		staysOnlineMock: vi.fn<() => boolean>(),
	}),
);

vi.mock("#lib/api/users/favorites.ts", () => ({
	getFavoriteNote: vi.fn(),
	invalidateFavoriteNote: vi.fn(),
}));
vi.mock("#lib/api/users/profiles.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/users/profiles.ts")>()),
	getProfile: getProfileMock,
}));
vi.mock("#lib/grid/profile-reach.ts", () => ({
	getUnlockedProfile: getUnlockedProfileMock,
	reachingProfile: vi.fn(),
}));
vi.mock("#lib/presence/presence-gate.ts", () => ({
	staysOnline: staysOnlineMock,
}));

import type { Profile } from "#lib/model/users/profiles.ts";
import { ProfileState } from "./profile-state.svelte";

const PROFILE_ID = 100001;

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

const profile = (profileType: string) =>
	({ profileId: PROFILE_ID, isFavorite: false, profileType }) as Profile;

const create = () =>
	new ProfileState({ profileId: PROFILE_ID, ourProfileId: 42 });

beforeEach(() => {
	vi.resetAllMocks();
	staysOnlineMock.mockReturnValue(true);
	getProfileMock.mockResolvedValue(profile("PARTIAL"));
	getUnlockedProfileMock.mockResolvedValue(profile("FULL"));
});

describe("opening a profile Grindr returns only in part", () => {
	it("replaces it with the full profile", async () => {
		const state = create();
		state.activate();
		await flush();
		expect(state.profile?.profileType).toBe("FULL");
	});

	it("waits until the profile is the active one", async () => {
		const state = create();
		await flush();
		expect(getUnlockedProfileMock).not.toHaveBeenCalled();

		state.activate();
		state.deactivate();
		state.activate();
		await flush();
		expect(getUnlockedProfileMock).toHaveBeenCalledExactlyOnceWith(
			PROFILE_ID,
		);
	});

	it("keeps the user offline when they don't stay online", async () => {
		staysOnlineMock.mockReturnValue(false);
		const state = create();
		state.activate();
		await flush();
		expect(getUnlockedProfileMock).not.toHaveBeenCalled();
		expect(state.profile?.profileType).toBe("PARTIAL");
	});

	it("keeps the partial profile when it stays out of reach", async () => {
		getUnlockedProfileMock.mockResolvedValue(null);
		const state = create();
		state.activate();
		await flush();
		expect(state.profile?.profileType).toBe("PARTIAL");
		expect(state.error).toBeNull();
	});

	it("loads nothing extra for a full profile", async () => {
		getProfileMock.mockResolvedValue(profile("FULL"));
		const state = create();
		state.activate();
		await flush();
		expect(getUnlockedProfileMock).not.toHaveBeenCalled();
	});
});

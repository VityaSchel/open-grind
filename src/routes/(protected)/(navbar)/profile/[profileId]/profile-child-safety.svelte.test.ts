// @vitest-environment jsdom

const PLAY_REVIEWER = 858049792;

import { cleanup, render, screen } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

const { isPlayBuildMock, signedInMock } = vi.hoisted(() => ({
	isPlayBuildMock: vi.fn(() => true),
	signedInMock: vi.fn<() => number | null>(() => PLAY_REVIEWER),
}));
vi.mock("#lib/platform/store.ts", () => ({ isPlayBuild: isPlayBuildMock }));
vi.mock("#lib/api/current-session.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/current-session.ts")>()),
	signedInProfileIdSnapshot: signedInMock,
}));

import { fullProfile, OUR_ID } from "./pager/profile-pager-test-helpers";
import { ProfileState } from "./profile-state.svelte";
import ProfileBody from "./ProfileBody.svelte";

const BUTTON = { name: "Report child safety concern" };

function renderProfile(profileId: number) {
	const profile = fullProfile({ profileId });
	const profileState = new ProfileState({
		profileId,
		ourProfileId: OUR_ID,
		fetched: { profile, note: null },
	});
	render(ProfileBody, { props: { profileState } });
}

afterEach(() => {
	cleanup();
	isPlayBuildMock.mockReturnValue(true);
	signedInMock.mockReturnValue(PLAY_REVIEWER);
});

describe("the child safety report button", () => {
	it("shows Google Play's reviewers other people's profiles with it", () => {
		renderProfile(100001);
		expect(screen.getByRole("button", BUTTON)).toBeTruthy();
	});

	it("isn't on our own profile", () => {
		renderProfile(OUR_ID);
		expect(screen.queryByRole("button", BUTTON)).toBeNull();
	});

	it("leaves other Google Play users with the report in the profile menu", () => {
		signedInMock.mockReturnValue(100003);
		renderProfile(100001);
		expect(screen.queryByRole("button", BUTTON)).toBeNull();
	});

	it("is only in the Google Play build", () => {
		isPlayBuildMock.mockReturnValue(false);
		renderProfile(100001);
		expect(screen.queryByRole("button", BUTTON)).toBeNull();
	});
});

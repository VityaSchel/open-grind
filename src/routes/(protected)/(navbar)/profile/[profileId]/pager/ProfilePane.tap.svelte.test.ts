// @vitest-environment jsdom

import { cleanup, fireEvent, screen } from "@testing-library/svelte";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
	getProfile: vi.fn(),
	refreshProfile: vi.fn(),
	sendTap: vi.fn(),
	toastError: vi.fn(),
}));

vi.mock("svelte-sonner", () => ({ toast: { error: mocks.toastError } }));
vi.mock("#lib/api/interest/taps.ts", () => ({ sendTap: mocks.sendTap }));
vi.mock("#lib/api/users/profiles.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/users/profiles.ts")>()),
	getProfile: mocks.getProfile,
	refreshProfile: mocks.refreshProfile,
}));
vi.mock("#lib/api/users/favorites.ts", () => ({
	getFavoriteNote: vi.fn(),
	invalidateFavoriteNote: vi.fn(),
}));
vi.mock("#lib/components/feedback/DataRefreshControl.svelte", () => ({
	default: vi.fn(),
}));

import { ApiError } from "#lib/api/api-error.ts";
import { TapType } from "#lib/model/interest/taps.ts";
import { runningOn } from "#lib/test/platform.ts";
import { fullProfile } from "./profile-pager-test-helpers";
import { gridRow, PROFILE_ID, renderPane } from "./profile-pane-test-helpers";

beforeEach(() => {
	vi.resetAllMocks();
	runningOn("android");
	vi.spyOn(console, "error").mockImplementation(() => {});
});

afterEach(() => {
	cleanup();
	vi.restoreAllMocks();
});

it("shows the tap already sent when Grindr refuses another one", async () => {
	const profile = fullProfile({ profileId: PROFILE_ID });
	mocks.getProfile.mockResolvedValue(profile);
	mocks.refreshProfile.mockResolvedValue({
		...profile,
		tapType: TapType.Friendly,
		tapped: true,
	});
	mocks.sendTap.mockRejectedValue(
		new ApiError({
			message: "Too Early",
			request: { method: "POST", path: "/v2/taps/add" },
			response: { status: 425, body: "" },
		}),
	);
	renderPane({ active: true, row: gridRow() });

	await fireEvent.click(
		await screen.findByRole("button", { name: "Send a Fire tap" }),
	);

	expect(
		await screen.findByRole("button", { name: "Cookie tap sent" }),
	).toBeTruthy();
	expect(mocks.toastError).toHaveBeenCalledExactlyOnceWith(
		"You can tap each profile once every 24 hours",
	);
	expect(mocks.refreshProfile).toHaveBeenCalledExactlyOnceWith(PROFILE_ID);
});

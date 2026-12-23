import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { runningOn } from "#lib/test/platform.ts";
import { setVisibility } from "#lib/test/visibility.ts";

const { connectedHandlers, getGridMock, getReceivedTapsMock } = vi.hoisted(
	() => ({
		connectedHandlers: [] as (() => void)[],
		getGridMock: vi.fn(),
		getReceivedTapsMock: vi.fn(),
	}),
);

vi.mock("@tauri-apps/api/core", async (importOriginal) => ({
	...(await importOriginal<typeof import("@tauri-apps/api/core")>()),
	invoke: () => Promise.resolve(),
}));
vi.mock("@tauri-apps/api/event", () => ({
	listen: () => Promise.resolve(() => {}),
}));
vi.mock("#lib/api/feature-flags-state.svelte.ts", () => ({
	genderFilterFlag: () => false,
	refreshFeatureFlags: () => Promise.resolve(),
}));
vi.mock("#lib/api/methods.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/methods.ts")>()),
	callMethod: () =>
		Promise.resolve({ profileId: 1, expiresAt: null, stale: false }),
}));
vi.mock("#lib/api/interest/taps.ts", () => ({
	getReceivedTaps: getReceivedTapsMock,
}));
vi.mock("#lib/api/browse/blocks.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/browse/blocks.ts")>()),
	markBlockedProfilesUnviewable: () => Promise.resolve(),
}));
vi.mock("#lib/api/browse/hides.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/browse/hides.ts")>()),
	markHiddenProfilesUnviewable: () => Promise.resolve(),
}));
vi.mock("#lib/grid/grid.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/grid/grid.ts")>()),
	getGrid: getGridMock,
}));
vi.mock("#lib/app-data/preferences.svelte.ts", async (importOriginal) => ({
	...(await importOriginal<
		typeof import("#lib/app-data/preferences.svelte.ts")
	>()),
	getPreferences: () => Promise.resolve({}),
	preferencesLoaded: () => true,
	preferencesSnapshot: () => ({ geohash: null, stayOnline: true }),
	setPreferences: () => Promise.resolve(),
}));
vi.mock("#lib/entitlements/honduras-hold.ts", () => ({
	atHomeLocation: (request: () => Promise<unknown>) => request(),
	awaitHomeLocation: () => Promise.resolve(),
}));
vi.mock("#lib/location/auto-location.ts", () => ({
	autoLocation: {
		resolveGeohash: (geohash: string) => Promise.resolve(geohash),
	},
}));
vi.mock("#lib/ws.svelte.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/ws.svelte.ts")>()),
	ws: {
		on: () => Promise.resolve(() => {}),
		onConnected(handler: () => void) {
			connectedHandlers.push(handler);
			return Promise.resolve(() => {});
		},
		onEventsDropped: () => Promise.resolve(() => {}),
		onEventRejected: () => () => {},
	},
}));
import { gridState } from "#lib/grid/grid-state.svelte.ts";
import { TapsState } from "#lib/interest/taps-state.svelte.ts";

const SECOND_MS = 1000;

beforeEach(() => {
	vi.useFakeTimers();
	runningOn("ios");
	getGridMock.mockResolvedValue({
		items: [{ id: 1, type: "lazy" }],
		nextPage: null,
	});
	getReceivedTapsMock.mockResolvedValue({ profiles: [] });
});

afterEach(() => {
	vi.useRealTimers();
});

it("refreshes taps again but not the grid when the connection follows a return, and both after a later loss", async () => {
	const connect = () => connectedHandlers[0]?.();
	const pass = (ms: number) => vi.advanceTimersByTimeAsync(ms);
	const taps = new TapsState({ ourProfileId: 1 });
	gridState.load("9q8yyk8ytpxr");
	connect();

	for (const connectedAfterMs of [SECOND_MS, 3 * SECOND_MS]) {
		await pass(10 * SECOND_MS);
		getGridMock.mockClear();
		getReceivedTapsMock.mockClear();

		setVisibility("hidden");
		await pass(5 * SECOND_MS);
		setVisibility("visible");
		await pass(connectedAfterMs);
		expect(getGridMock).toHaveBeenCalledOnce();
		expect(getReceivedTapsMock).toHaveBeenCalledOnce();

		connect();
		await pass(0);
		expect(getGridMock).toHaveBeenCalledOnce();
		expect(getReceivedTapsMock).toHaveBeenCalledTimes(2);
	}

	await pass(20 * SECOND_MS);
	connect();
	await pass(0);
	expect(getGridMock).toHaveBeenCalledTimes(2);
	expect(getReceivedTapsMock).toHaveBeenCalledTimes(3);
	taps.destroy();
});

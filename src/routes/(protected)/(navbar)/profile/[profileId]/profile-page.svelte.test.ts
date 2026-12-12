import { cleanup, render } from "@testing-library/svelte";
import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { NavigationType } from "$app/navigation";

import {
	closeScreenLanding,
	openScreenLanding,
} from "#lib/components/navigation/stack/screen-root.ts";
import { makeStack } from "#lib/platform/system-back-gesture-test-helpers.svelte.ts";
import { attachSystemBackGesture } from "#lib/platform/system-back-gesture.svelte.ts";
import { runningOn } from "#lib/test/platform.ts";
import { HISTORY_METADATA_KEY } from "#lib/util/history-index.ts";
import { fakePagerLayout, WIDTH } from "#lib/util/snap-pager-test-helpers.ts";
import type { Profile } from "#lib/model/users/profiles.ts";
import ProfilePage from "./+page.svelte";
import {
	flush,
	fullProfile,
	gridSource,
	OUR_ID,
} from "./pager/profile-pager-test-helpers";

const A = 100001;
const B = 100002;
const C = 100003;
const D = 100004;

const {
	getProfileMock,
	recordProfileViewMock,
	profileMediaUrlMock,
	isPhotoSwipeBusyMock,
	onPhotoSwipeOpeningMock,
	goto,
	afterNavigate,
	navigating,
	page,
	grid,
} = vi.hoisted(() => ({
	getProfileMock: vi.fn<(profileId: number) => Promise<Profile>>(),
	recordProfileViewMock:
		vi.fn<(view: { profileId: number }) => Promise<void>>(),
	profileMediaUrlMock: vi.fn(
		({ mediaHash, size }: { mediaHash: string; size: string }) =>
			`https://cdn.test/${size}/${mediaHash}`,
	),
	isPhotoSwipeBusyMock: vi.fn<() => boolean>(),
	onPhotoSwipeOpeningMock: vi.fn<(listener: () => void) => () => void>(),
	goto: vi.fn<(...args: unknown[]) => Promise<void>>(),
	afterNavigate: vi.fn<(callback: () => void) => void>(),
	navigating: {
		type: null as NavigationType | null,
		to: null as { url: URL } | null,
	},
	page: {
		params: { profileId: "" },
		state: {},
		url: new URL("https://app.test/"),
	},
	grid: { source: null as ReturnType<typeof gridSource> | null },
}));

vi.mock("$app/navigation", () => ({
	goto,
	afterNavigate,
	beforeNavigate: vi.fn(),
}));
vi.mock("$app/state", () => ({ navigating, page }));
vi.mock("#lib/grid/grid-state.svelte.ts", () => ({
	get gridState() {
		return grid.source;
	},
}));
vi.mock("#lib/api/users/profiles.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/users/profiles.ts")>()),
	getProfile: getProfileMock,
}));
vi.mock("#lib/api/users/favorites.ts", () => ({
	getFavoriteNote: vi.fn(),
	invalidateFavoriteNote: vi.fn(),
}));
vi.mock("#lib/api/interest/views.ts", () => ({
	recordProfileView: recordProfileViewMock,
}));
vi.mock("#lib/app-data/preferences.svelte.ts", async (importOriginal) => ({
	...(await importOriginal<
		typeof import("#lib/app-data/preferences.svelte.ts")
	>()),
	getPreferences: () => Promise.resolve({ revealProfileViews: true }),
}));
vi.mock("#lib/util/media.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/util/media.ts")>()),
	profileMediaUrl: profileMediaUrlMock,
}));
vi.mock("#lib/util/photoswipe/index.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/util/photoswipe/index.ts")>()),
	isPhotoSwipeBusy: isPhotoSwipeBusyMock,
	onPhotoSwipeOpening: onPhotoSwipeOpeningMock,
}));
vi.mock("#lib/components/feedback/DataRefreshControl.svelte", () => ({
	default: () => {},
}));

const COMMIT = {
	replace: true,
	reset: false,
	state: { profileOrigin: "browse" },
};

async function openProfile({
	gridIds,
	profileId,
	origin,
	historyIndex,
}: {
	gridIds: number[];
	profileId: number;
	origin?: "browse";
	historyIndex?: number;
}) {
	grid.source = gridSource({ ids: gridIds });
	page.params.profileId = String(profileId);
	page.state = origin ? { profileOrigin: origin } : {};
	page.url = new URL(`https://app.test/profile/${profileId}`);
	window.history.replaceState(
		historyIndex === undefined
			? null
			: { [HISTORY_METADATA_KEY]: { historyIndex } },
		"",
		`/profile/${profileId}`,
	);

	const layout = fakePagerLayout({
		mount: () => {
			const { container } = render(ProfilePage, {
				props: {
					params: { profileId: String(profileId) },
					data: { ourProfileId: OUR_ID },
				},
			});
			const pager = container.querySelector<HTMLElement>(
				'[data-slot="profile-pager"]',
			);
			if (!pager) throw new Error("profile pager not mounted");
			return pager;
		},
	});
	layout.measure(WIDTH);
	await flush();
	const host = layout.node;
	const panes = () =>
		[
			...host.querySelectorAll<HTMLElement>('[data-slot="profile-pane"]'),
		].map((section) => ({
			section,
			left: section.style.left,
			name: section.querySelector("h1")?.textContent.trim(),
			active: !section.hasAttribute("aria-hidden"),
		}));

	return {
		host,
		panes,
		locked: () =>
			panes()
				.filter(({ section }) => section.inert)
				.map(({ left }) => left),
		touch: layout.touch,
		scrollTo: layout.scrollTo,
		scroll: async (left: number) => {
			layout.scroll(left);
			await flush();
		},
	};
}

const fetchedIds = () => getProfileMock.mock.calls.map(([id]) => id);

const viewedIds = () =>
	recordProfileViewMock.mock.calls.map(([{ profileId }]) => profileId);

beforeEach(() => {
	vi.clearAllMocks();
	navigating.type = null;
	navigating.to = null;
	getProfileMock.mockImplementation((profileId: number) =>
		Promise.resolve(
			fullProfile({
				profileId,
				displayName: `Loaded ${profileId}`,
				mediaHashes: [`photo-${profileId}`],
			}),
		),
	);
	recordProfileViewMock.mockResolvedValue(undefined);
	isPhotoSwipeBusyMock.mockReturnValue(false);
	onPhotoSwipeOpeningMock.mockReturnValue(() => {});
	goto.mockReturnValue(new Promise(() => {}));
	runningOn("windows");
});

afterEach(() => {
	cleanup();
	vi.unstubAllGlobals();
});

describe("the profile page entered from Browse", () => {
	it("loads both neighbors but records a view only for the opened profile", async () => {
		await openProfile({
			gridIds: [A, B, C],
			profileId: B,
			origin: "browse",
		});

		expect(fetchedIds().toSorted((left, right) => left - right)).toEqual([
			A,
			B,
			C,
		]);
		expect(viewedIds()).toEqual([B]);
	});

	it("keeps both neighbors out of assistive tech and input", async () => {
		const pager = await openProfile({
			gridIds: [A, B, C],
			profileId: B,
			origin: "browse",
		});

		expect(
			pager
				.panes()
				.map(({ left, name, active }) => ({ left, name, active })),
		).toEqual([
			{ left: "0%", name: `Loaded ${A}`, active: false },
			{ left: "100%", name: `Loaded ${B}`, active: true },
			{ left: "200%", name: `Loaded ${C}`, active: false },
		]);
		for (const { section, active } of pager.panes())
			expect(section.querySelector("main")!.inert).toBe(!active);
		expect(
			pager.host.querySelectorAll('[data-slot="profile-scroller"]'),
		).toHaveLength(1);
	});

	it("shows every pane's photo at full size, never the grid thumbnail", async () => {
		await openProfile({
			gridIds: [A, B, C],
			profileId: B,
			origin: "browse",
		});

		const sizes = profileMediaUrlMock.mock.calls.map(([{ size }]) => size);
		const hashes = profileMediaUrlMock.mock.calls.map(
			([{ mediaHash }]) => mediaHash,
		);
		expect(new Set(hashes)).toEqual(
			new Set([`photo-${A}`, `photo-${B}`, `photo-${C}`]),
		);
		expect(new Set(sizes)).toEqual(new Set(["full"]));
	});

	it("commits the profile the pager comes to rest on", async () => {
		const pager = await openProfile({
			gridIds: [A, B, C],
			profileId: B,
			origin: "browse",
		});

		await pager.scroll(2 * WIDTH);

		expect(goto).toHaveBeenCalledExactlyOnceWith(`/profile/${C}`, COMMIT);
		expect(viewedIds()).toEqual([B, C]);
		expect(pager.panes().find(({ active }) => active)?.left).toBe("200%");
	});

	it("commits nothing while a traversal is in flight", async () => {
		const pager = await openProfile({
			gridIds: [A, B, C],
			profileId: B,
			origin: "browse",
		});
		navigating.type = "popstate";
		navigating.to = { url: new URL("https://app.test/") };

		await pager.scroll(2 * WIDTH);

		expect(goto).not.toHaveBeenCalled();
		expect(viewedIds()).toEqual([B]);
		expect(pager.panes().find(({ active }) => active)?.left).toBe("100%");
	});

	it("commits a rest a traversal held back once that navigation ends", async () => {
		const pager = await openProfile({
			gridIds: [A, B, C],
			profileId: B,
			origin: "browse",
		});
		navigating.type = "popstate";
		navigating.to = { url: new URL("https://app.test/") };
		await pager.scroll(2 * WIDTH);
		expect(goto).not.toHaveBeenCalled();

		navigating.type = null;
		navigating.to = null;
		for (const [navigated] of afterNavigate.mock.calls) navigated();
		await flush();

		expect(goto).toHaveBeenCalledExactlyOnceWith(`/profile/${C}`, COMMIT);
		expect(viewedIds()).toEqual([B, C]);
	});

	it("commits nothing while the photo viewer is open", async () => {
		const pager = await openProfile({
			gridIds: [A, B, C],
			profileId: B,
			origin: "browse",
		});
		isPhotoSwipeBusyMock.mockReturnValue(true);

		await pager.scroll(2 * WIDTH);

		expect(goto).not.toHaveBeenCalled();
		expect(viewedIds()).toEqual([B]);
	});

	it("replaces its own commit that is still loading", async () => {
		const pager = await openProfile({
			gridIds: [A, B, C],
			profileId: B,
			origin: "browse",
		});

		await pager.scroll(2 * WIDTH);
		navigating.type = "goto";
		navigating.to = { url: new URL(`https://app.test/profile/${C}`) };
		await pager.scroll(WIDTH);

		expect(goto.mock.calls).toEqual([
			[`/profile/${C}`, COMMIT],
			[`/profile/${B}`, COMMIT],
		]);
		expect(viewedIds()).toEqual([B, C]);
	});

	it("loads the profile after next as soon as the pager leaves the open one", async () => {
		const pager = await openProfile({
			gridIds: [A, B, C, D],
			profileId: B,
			origin: "browse",
		});

		await pager.scroll(WIDTH + 0.5);
		expect(fetchedIds()).not.toContain(D);

		await pager.scroll(WIDTH + 2);
		expect(fetchedIds()).toContain(D);
		expect(viewedIds()).toEqual([B]);
	});
});

describe("the profile page between two profiles", () => {
	const openSecondOfFour = () =>
		openProfile({ gridIds: [A, B, C, D], profileId: B, origin: "browse" });

	async function pressArrowRight() {
		window.dispatchEvent(
			new KeyboardEvent("keydown", {
				key: "ArrowRight",
				code: "ArrowRight",
				bubbles: true,
			}),
		);
		await flush();
	}

	it("locks the incoming profile under a held finger until it is more than half in, then the one being left", async () => {
		const pager = await openSecondOfFour();
		expect(pager.locked()).toEqual([]);

		pager.touch("touchstart");
		await pager.scroll(1.4 * WIDTH);
		expect(pager.locked()).toEqual(["200%"]);

		await pager.scroll(1.6 * WIDTH);
		expect(pager.locked()).toEqual(["100%"]);
	});

	it("locks the profile a lifted finger flings away from before the pager is halfway, and nothing once it lands", async () => {
		const pager = await openSecondOfFour();

		pager.touch("touchstart");
		await pager.scroll(1.2 * WIDTH);
		pager.touch("touchend");
		await pager.scroll(1.3 * WIDTH);
		expect(pager.locked()).toEqual(["100%"]);

		await pager.scroll(2 * WIDTH);
		expect(pager.locked()).toEqual([]);
		expect(pager.panes().find(({ active }) => active)?.left).toBe("200%");
	});

	it("locks the incoming profile again when a released pager turns back", async () => {
		const pager = await openSecondOfFour();

		pager.touch("touchstart");
		await pager.scroll(1.3 * WIDTH);
		pager.touch("touchend");
		await pager.scroll(1.4 * WIDTH);
		expect(pager.locked()).toEqual(["100%"]);

		await pager.scroll(1.35 * WIDTH);
		expect(pager.locked()).toEqual(["200%"]);

		await pager.scroll(WIDTH);
		expect(pager.locked()).toEqual([]);
		expect(goto).not.toHaveBeenCalled();
	});

	it("locks every profile an arrow-key step passes, from its first scroll to its landing", async () => {
		const pager = await openSecondOfFour();

		await pressArrowRight();
		expect(pager.scrollTo).toHaveBeenLastCalledWith({
			left: 2 * WIDTH,
			behavior: "smooth",
		});
		expect(pager.locked()).toEqual([]);

		await pager.scroll(1.1 * WIDTH);
		expect(pager.locked()).toEqual(["100%"]);

		await pressArrowRight();
		await pager.scroll(1.5 * WIDTH);
		expect(pager.locked()).toEqual(["100%", "200%"]);

		await pager.scroll(2.5 * WIDTH);
		expect(pager.locked()).toEqual(["200%"]);

		await pager.scroll(3 * WIDTH);
		expect(pager.locked()).toEqual([]);
		expect(goto).toHaveBeenCalledExactlyOnceWith(`/profile/${D}`, COMMIT);
	});

	it("locks nothing once an opening photo viewer puts the pager back on the open profile", async () => {
		const pager = await openSecondOfFour();
		pager.touch("touchstart");
		await pager.scroll(1.6 * WIDTH);
		expect(pager.locked()).toEqual(["100%"]);

		for (const [opening] of onPhotoSwipeOpeningMock.mock.calls) opening();
		await flush();

		expect(pager.scrollTo).toHaveBeenLastCalledWith({
			left: WIDTH,
			behavior: "instant",
		});
		expect(pager.locked()).toEqual([]);
	});
});

describe("the profile page entered from anywhere else", () => {
	it("opens the profile alone", async () => {
		const pager = await openProfile({ gridIds: [A, B, C], profileId: B });

		expect(
			pager.host.querySelectorAll('[data-slot="profile-pager-stop"]'),
		).toHaveLength(1);
		expect(pager.panes().map(({ name }) => name)).toEqual([`Loaded ${B}`]);
		expect(fetchedIds()).toEqual([B]);
		expect(viewedIds()).toEqual([B]);
	});
});

describe("the profile page under a back swipe", () => {
	const scroller = (host: HTMLElement) =>
		host.querySelector<HTMLElement>('[data-slot="profile-scroller"]')!;
	const photos = (host: HTMLElement) =>
		scroller(host).querySelector<HTMLElement>(
			'[data-slot="image-carousel-scroller"]',
		)!;

	async function landOn(options: Parameters<typeof openProfile>[0]) {
		const landing = openScreenLanding();
		const opened = await openProfile(options);
		closeScreenLanding(landing);
		await landing.released();
		return opened;
	}

	it("commits no rest while a back swipe moves the screen, and the rest it held back once the swipe lets go", async () => {
		const swipe = makeStack({ offers: false });
		const detach = attachSystemBackGesture(swipe.stack);
		const pager = await openProfile({
			gridIds: [A, B, C],
			profileId: B,
			origin: "browse",
		});
		swipe.slide(true);
		flushSync();

		await pager.scroll(2 * WIDTH);
		expect(goto).not.toHaveBeenCalled();

		swipe.slide(false);
		flushSync();
		expect(goto).toHaveBeenCalledExactlyOnceWith(`/profile/${C}`, COMMIT);
		detach();
	});

	it("scrolls a profile a traversal comes back to where the reader left it", async () => {
		const left = await openProfile({
			gridIds: [A, B],
			profileId: B,
			historyIndex: 4,
		});
		scroller(left.host).scrollTop = 640;
		scroller(left.host).dispatchEvent(new Event("scroll"));
		cleanup();

		navigating.type = "popstate";
		const back = await landOn({
			gridIds: [A, B],
			profileId: B,
			historyIndex: 4,
		});

		expect(scroller(back.host).scrollTop).toBe(640);
	});

	it("shows the photo a traversal comes back to where the reader left it", async () => {
		const left = await openProfile({
			gridIds: [A, B],
			profileId: B,
			historyIndex: 4,
		});
		photos(left.host).scrollTop = 960;
		photos(left.host).dispatchEvent(new Event("scroll"));
		cleanup();

		navigating.type = "popstate";
		const back = await landOn({
			gridIds: [A, B],
			profileId: B,
			historyIndex: 4,
		});

		expect(photos(back.host).scrollTop).toBe(960);
	});

	it("opens a profile pushed onto that entry again at the top", async () => {
		const left = await openProfile({
			gridIds: [A, B],
			profileId: B,
			historyIndex: 4,
		});
		scroller(left.host).scrollTop = 640;
		scroller(left.host).dispatchEvent(new Event("scroll"));
		cleanup();

		const again = await landOn({
			gridIds: [A, B],
			profileId: B,
			historyIndex: 4,
		});

		expect(scroller(again.host).scrollTop).toBe(0);
	});

	it("holds the landing picture until the profile it opens on has its data", async () => {
		let loaded!: (profile: Profile) => void;
		getProfileMock.mockReturnValue(
			new Promise((resolve) => {
				loaded = resolve;
			}),
		);
		const landing = openScreenLanding();
		await openProfile({ gridIds: [A, B], profileId: B });
		closeScreenLanding(landing);
		const released = vi.fn();
		void landing.released().then(released);

		await flush();
		expect(released).not.toHaveBeenCalled();

		loaded(fullProfile({ profileId: B }));
		await vi.waitFor(() => expect(released).toHaveBeenCalledOnce());
	});
});

// @vitest-environment jsdom

import {
	afterEach,
	beforeAll,
	beforeEach,
	describe,
	expect,
	it,
	vi,
} from "vitest";

import { PSEUDO_MESSAGE } from "#lib/i18n/fixtures/pseudo-message.ts";
import { runningOn } from "#lib/test/platform.ts";
import {
	installedBy,
	updateApiFake,
} from "#lib/updates/updates-test-helpers.ts";
import type { SupportedPlatform } from "#lib/platform/os.ts";
import type { Capability } from "#lib/updates/types.ts";

const PRIVACY_POLICY = "https://opengrind.org/privacy";
const FOREIGN_SIGNER = {
	state: "unsupported",
	detail: { reason: "foreignSigner" },
} satisfies Capability;
const FDROID_BUILD = installedBy("org.fdroid.fdroid");
const SELF_UPDATING = {
	state: "supported",
	detail: { payloadSuffix: "universal-release.apk", canInstallNow: true },
} satisfies Capability;
const READ_ONLY_INSTALL = {
	state: "unsupported",
	detail: {
		reason: "locationNotWritable",
		detail: { path: "/opt/open-grind" },
	},
} satisfies Capability;
const DISTRIBUTION_PACKAGE = {
	state: "unsupported",
	detail: { reason: "noReleaseArtifacts", detail: { target: "flatpak" } },
} satisfies Capability;
const SUBSCREENS = [
	{ name: "Language English", href: "/settings/app/language" },
	{ name: "Display", href: "/settings/app/display" },
	{ name: "Notifications", href: "/settings/app/notifications" },
	{ name: "Privacy", href: "/settings/app/privacy" },
	{ name: "Security", href: "/settings/app/security" },
];
const SUBSCREENS_WITHOUT_NOTIFICATIONS = SUBSCREENS.filter(
	({ name }) => name !== "Notifications",
);
const UPDATES = { name: "Updates", href: "/settings/app/updates" };
const ABOUT = [
	{ name: "Privacy policy", href: PRIVACY_POLICY },
	{ name: "Credits & Licenses", href: "/settings/app/credits" },
];

const fake = updateApiFake();
const { capabilityApi, linkOpener, helperApi, iosDelivery } = vi.hoisted(
	() => ({
		capabilityApi: {
			getUpdateCapability: vi.fn<() => Promise<Capability>>(),
		},
		linkOpener: { openExternalLink: vi.fn() },
		helperApi: { helperState: vi.fn<() => Promise<string>>() },
		iosDelivery: { deliversDirectlyOnIos: vi.fn<() => boolean>() },
	}),
);

vi.mock("#lib/updates/index.ts", async () => ({
	...(await import("#lib/updates/types.ts")),
	...(await import("#lib/updates/components.ts")),
	...fake.api,
	...capabilityApi,
}));
vi.mock("#lib/platform/link-opener.ts", () => linkOpener);
vi.mock("#lib/push/helper.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/push/helper.ts")>()),
	...helperApi,
}));
vi.mock("#lib/push/ios-delivery.svelte.ts", async (importOriginal) => ({
	...(await importOriginal<
		typeof import("#lib/push/ios-delivery.svelte.ts")
	>()),
	...iosDelivery,
}));

let testing: typeof import("@testing-library/svelte");

async function opened({
	capability,
	platform = "android",
}: {
	capability: Capability;
	platform?: SupportedPlatform;
}) {
	capabilityApi.getUpdateCapability.mockResolvedValue(capability);
	runningOn(platform);
	testing = await import("@testing-library/svelte");
	const { hydrateUpdateCapability } =
		await import("#lib/updates/capability.svelte.ts");
	await hydrateUpdateCapability();
	const { default: AppSettingsPage } = await import("./+page.svelte");
	testing.render(AppSettingsPage);
	return testing.screen;
}

function rowName(link: Element): string {
	return [
		...link.querySelectorAll(
			'[data-slot="item-title"], [data-slot="language-setting-current"]',
		),
	]
		.map((part) => part.textContent.trim())
		.join(" ");
}

function rows(): { name: string; href: string | null }[] {
	return testing.screen
		.getAllByRole("link")
		.map((link) => ({
			name: rowName(link),
			href: link.getAttribute("href"),
		}));
}

function groups(): string[][] {
	const found: string[][] = [[]];
	for (const element of document.querySelectorAll('a, [role="separator"]')) {
		if (element.getAttribute("role") === "separator") found.push([]);
		else found.at(-1)!.push(rowName(element));
	}
	return found;
}

function descriptions(): Record<string, string> {
	return Object.fromEntries(
		testing.screen.getAllByRole("link").flatMap((link) => {
			const description = link.querySelector(
				'[data-slot="item-description"]',
			);
			return description
				? [[rowName(link), description.textContent.trim()]]
				: [];
		}),
	);
}

beforeAll(async () => {
	await import("@testing-library/svelte");
	await import("./+page.svelte");
}, 90_000);

beforeEach(() => {
	vi.resetModules();
	vi.clearAllMocks();
	fake.reset();
	helperApi.helperState.mockResolvedValue("notApplicable");
	iosDelivery.deliversDirectlyOnIos.mockReturnValue(false);
});

afterEach(() => {
	testing.cleanup();
	vi.unstubAllEnvs();
});

describe("the app settings menu", () => {
	it("lists Language, the subscreens, then the privacy policy and the credits, under no headings", async () => {
		const screen = await opened({ capability: FDROID_BUILD });

		expect(rows()).toEqual([...SUBSCREENS, UPDATES, ...ABOUT]);
		expect(screen.queryAllByRole("heading")).toEqual([]);
	}, 60_000);

	it.each([
		{ capability: FDROID_BUILD, updates: ["Updates"] },
		{ capability: FOREIGN_SIGNER, updates: [] },
	])(
		"sets Language, the subscreens and the about rows apart, with $updates.length Updates rows",
		async ({ capability, updates }) => {
			await opened({ capability });

			expect(groups()).toEqual([
				["Language English"],
				[...SUBSCREENS.slice(1).map(({ name }) => name), ...updates],
				ABOUT.map(({ name }) => name),
			]);
		},
		60_000,
	);

	it.each([
		{
			build: "a self-updating build",
			capability: SELF_UPDATING,
			platform: "linux",
		},
		{
			build: "a store build signed by Open Grind",
			capability: FDROID_BUILD,
			platform: "android",
		},
		{
			build: "a desktop build installed where it can’t update itself",
			capability: READ_ONLY_INSTALL,
			platform: "linux",
		},
	] as const)(
		"offers Updates on $build",
		async ({ capability, platform }) => {
			await opened({ capability, platform });

			expect(rows()).toEqual([...SUBSCREENS, UPDATES, ...ABOUT]);
		},
		60_000,
	);

	it.each([
		{
			build: "a build someone else signed",
			capability: FOREIGN_SIGNER,
			platform: "android",
		},
		{
			build: "a distribution package",
			capability: DISTRIBUTION_PACKAGE,
			platform: "linux",
		},
	] as const)(
		"leaves Updates out on $build",
		async ({ capability, platform }) => {
			await opened({ capability, platform });

			expect(rows()).toEqual([...SUBSCREENS, ...ABOUT]);
		},
		60_000,
	);

	it("keeps the Language row in a release build that offers only English", async () => {
		vi.stubEnv("DEV", false);
		vi.doMock("#lib/i18n/shipped-files.ts", () => ({ shippedFiles: {} }));
		const screen = await opened({ capability: FOREIGN_SIGNER });
		const { locales } = await import("#lib/i18n/index.ts");
		vi.doUnmock("#lib/i18n/shipped-files.ts");

		expect(locales).toEqual(["en"]);
		expect(
			screen.getByRole("link", { name: "Language English" }),
		).toBeTruthy();
	}, 60_000);

	it("opens the privacy policy in the system browser", async () => {
		const screen = await opened({ capability: FOREIGN_SIGNER });

		screen.getByRole("link", { name: "Privacy policy" }).click();

		expect(linkOpener.openExternalLink).toHaveBeenCalledExactlyOnceWith(
			PRIVACY_POLICY,
		);
	}, 60_000);

	it.each([
		{
			platform: "android",
			display: "Units, blur level, haptics",
			notifications: "Push notifications, categories",
			security: "App icon & name, PIN",
		},
		{
			platform: "macos",
			display: "Units, blur level, haptics",
			notifications: "Notification categories",
			security: "App icon & name, PIN",
		},
		{
			platform: "windows",
			display: "Units, blur level",
			notifications: "Notification categories",
			security: "App icon & name, PIN",
		},
		{
			platform: "linux",
			display: "Units, blur level",
			notifications: "Notification categories",
			security: "App icon & name, PIN",
		},
	] as const)(
		"describes Display, Notifications, Privacy and Security on $platform",
		async ({ platform, display, notifications, security }) => {
			const screen = await opened({
				capability: FOREIGN_SIGNER,
				platform,
			});
			const expected = {
				Display: display,
				Notifications: notifications,
				Privacy: "Message reads, profile views, GIPHY",
				Security: security,
			};

			expect(descriptions()).toEqual(expected);
			for (const [name, description] of Object.entries(expected)) {
				expect(
					screen.getByRole("link", { name, description }),
				).toBeTruthy();
			}
		},
		60_000,
	);

	it("leaves out the Notifications row on iOS, where notifications aren’t supported", async () => {
		const screen = await opened({
			capability: FOREIGN_SIGNER,
			platform: "ios",
		});

		expect(rows()).toEqual([...SUBSCREENS_WITHOUT_NOTIFICATIONS, ...ABOUT]);
		expect(descriptions()).toEqual({
			Display: "Units, blur level, haptics",
			Privacy: "Message reads, profile views, GIPHY",
			Security: "App icon, PIN",
		});
		expect(
			screen.getByRole("link", {
				name: "Security",
				description: "App icon, PIN",
			}),
		).toBeTruthy();
	}, 60_000);

	it("shows the Notifications row on a self-signed iOS build that offers Fast Mode through the helper", async () => {
		helperApi.helperState.mockResolvedValue("off");
		await opened({ capability: FOREIGN_SIGNER, platform: "ios" });

		await vi.waitFor(() => {
			expect(rows()).toEqual([...SUBSCREENS, ...ABOUT]);
		});
		expect(descriptions()).toMatchObject({ Notifications: "Fast Mode" });
	}, 60_000);

	it("shows the Notifications row on an iOS build that receives pushes itself", async () => {
		iosDelivery.deliversDirectlyOnIos.mockReturnValue(true);
		await opened({ capability: FOREIGN_SIGNER, platform: "ios" });

		expect(rows()).toEqual([...SUBSCREENS, ...ABOUT]);
		expect(descriptions()).toMatchObject({
			Notifications: "Push notifications, categories",
		});
	}, 60_000);

	it("follows the active locale", async () => {
		const screen = await opened({ capability: FDROID_BUILD });
		const titles = screen
			.getAllByRole("link")
			.map(
				(link) =>
					link.querySelector<HTMLElement>(
						'[data-slot="item-title"]',
					) ?? link,
			);
		const { setLocale } = await import("#lib/i18n/index.ts");

		await setLocale({ locale: "en-XA" });

		expect(titles).toHaveLength(SUBSCREENS.length + 1 + ABOUT.length);
		for (const title of titles) {
			expect(title.textContent.trim()).toMatch(PSEUDO_MESSAGE);
		}
		const described = document.querySelectorAll(
			'[data-slot="item-description"]',
		);
		expect(described).toHaveLength(4);
		for (const description of described) {
			expect(description.textContent.trim()).toMatch(PSEUDO_MESSAGE);
		}
	}, 60_000);
});

describe("the app settings menu on iOS", () => {
	it("leaves Updates out, because the app ships no updater", async () => {
		runningOn("ios");
		const actual = await vi.importActual<
			typeof import("#lib/updates/index.ts")
		>("#lib/updates/index.ts");
		fake.api.updatesAvailableHere.mockImplementation(
			actual.updatesAvailableHere,
		);
		const screen = await opened({
			capability: await actual.getUpdateCapability(),
			platform: "ios",
		});

		expect(rows()).toEqual([...SUBSCREENS_WITHOUT_NOTIFICATIONS, ...ABOUT]);
		expect(screen.queryByRole("link", { name: "Updates" })).toBeNull();
	}, 60_000);
});

import { readFileSync } from "node:fs";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { SupportedPlatform } from "#lib/platform/os.ts";

const platform = vi.hoisted(() => ({
	currentPlatform: vi.fn<() => SupportedPlatform>(),
}));
const capability = vi.hoisted(() => ({
	installedFromFdroid: vi.fn(() => false),
	updatesSelfManaged: vi.fn(() => false),
}));
const checks = vi.hoisted(() => ({ checkForUpdatesNow: vi.fn() }));
const links = vi.hoisted(() => ({ openExternalLink: vi.fn() }));

vi.mock("#lib/platform/os.ts", () => platform);
vi.mock("./capability.svelte", () => capability);
vi.mock("./update-checks", () => checks);
vi.mock("#lib/platform/link-opener.ts", () => links);

const { appUpdateRoute, updateApp } = await import("./app-update");

const GUIDE = "https://opengrind.org/guides/download";

beforeEach(() => {
	vi.clearAllMocks();
	vi.stubEnv("OPEN_GRIND_STORE", "");
	capability.installedFromFdroid.mockReturnValue(false);
	capability.updatesSelfManaged.mockReturnValue(false);
});

afterEach(() => {
	vi.unstubAllEnvs();
});

function on(host: SupportedPlatform): void {
	platform.currentPlatform.mockReturnValue(host);
}

describe("appUpdateRoute on Android", () => {
	beforeEach(() => on("android"));

	it("sends a Google Play build to its store listing, even when the updater would work", () => {
		vi.stubEnv("OPEN_GRIND_STORE", "play");
		capability.updatesSelfManaged.mockReturnValue(true);

		expect(appUpdateRoute()).toEqual({
			kind: "page",
			href: "https://play.google.com/store/apps/details?id=org.opengrind",
		});
	});

	it("sends an F-Droid install to its F-Droid page", () => {
		capability.installedFromFdroid.mockReturnValue(true);

		expect(appUpdateRoute()).toEqual({
			kind: "page",
			href: "https://f-droid.org/packages/org.opengrind/",
		});
	});

	it("uses the in-app updater on a build that updates itself", () => {
		capability.updatesSelfManaged.mockReturnValue(true);

		expect(appUpdateRoute()).toEqual({ kind: "updater" });
	});

	it("sends any other build to the Android downloads", () => {
		expect(appUpdateRoute()).toEqual({
			kind: "page",
			href: `${GUIDE}#android`,
		});
	});
});

describe("appUpdateRoute on desktop", () => {
	it.each(["linux", "macos", "windows"] as const)(
		"uses the in-app updater on %s when it updates itself",
		(host) => {
			on(host);
			capability.updatesSelfManaged.mockReturnValue(true);

			expect(appUpdateRoute()).toEqual({ kind: "updater" });
		},
	);

	it.each(["linux", "macos", "windows"] as const)(
		"sends %s to its downloads when something else manages updates",
		(host) => {
			on(host);

			expect(appUpdateRoute()).toEqual({
				kind: "page",
				href: `${GUIDE}#${host}`,
			});
		},
	);
});

describe("appUpdateRoute on iOS", () => {
	it("sends iOS to its downloads, since iOS has no in-app updater", () => {
		on("ios");
		capability.updatesSelfManaged.mockReturnValue(true);

		expect(appUpdateRoute()).toEqual({
			kind: "page",
			href: `${GUIDE}#ios`,
		});
	});
});

describe("updateApp", () => {
	it("checks for an update of Open Grind itself through the in-app updater", async () => {
		on("windows");
		capability.updatesSelfManaged.mockReturnValue(true);

		await updateApp();

		expect(checks.checkForUpdatesNow).toHaveBeenCalledWith({
			selfManaged: true,
			addonAvailable: false,
		});
		expect(links.openExternalLink).not.toHaveBeenCalled();
	});

	it("opens the store or download page otherwise", async () => {
		on("android");
		capability.installedFromFdroid.mockReturnValue(true);

		await updateApp();

		expect(links.openExternalLink).toHaveBeenCalledWith(
			"https://f-droid.org/packages/org.opengrind/",
		);
		expect(checks.checkForUpdatesNow).not.toHaveBeenCalled();
	});

	it.each(["android", "ios", "linux", "macos", "windows"] as const)(
		"links %s to a download section that exists",
		(host) => {
			on(host);
			const route = appUpdateRoute();
			if (route.kind !== "page") throw new Error("expected a page");
			const guide = new URL(route.href);
			const headings = readFileSync(
				`docs/content${guide.pathname}.md`,
				"utf8",
			)
				.split("\n")
				.filter((line) => line.startsWith("## "))
				.map((line) =>
					line.slice(3).trim().toLowerCase().replace(/\s+/g, "-"),
				);

			expect(headings).toContain(guide.hash.slice(1));
		},
	);
});

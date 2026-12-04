// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

const { showErrorToast, select } = vi.hoisted(() => ({
	showErrorToast: vi.fn(),
	select: vi.fn(),
}));
const host = vi.hoisted(() => ({ platform: "linux" }));

vi.mock("$app/state", () => ({
	page: { url: new URL("https://app.test/settings/app/discreet-icon") },
}));
vi.mock("#lib/api/error-toast.ts", () => ({ showErrorToast }));
vi.mock("#lib/platform/os.ts", () => ({
	currentPlatform: () => host.platform,
}));
vi.mock("#lib/platform/disguise.svelte.ts", async (importOriginal) => ({
	...(await importOriginal<
		typeof import("#lib/platform/disguise.svelte.ts")
	>()),
	currentDisguise: () => "original",
	disguisePresets: () => [{ id: "papizza", name: "Papizza" }],
	disguiseRenameNeedsAdmin: () => false,
	selectDisguise: select,
}));

import DiscreetIconPage from "./+page.svelte";

afterEach(() => {
	cleanup();
	showErrorToast.mockReset();
	select.mockReset();
	host.platform = "linux";
});

function renderPage() {
	render(DiscreetIconPage, {
		props: { data: { ourProfileId: 1, previews: {} }, params: {} },
	});
}

async function chooseAndFailWith(error: unknown): Promise<string> {
	select.mockRejectedValue(error);
	renderPage();

	await fireEvent.click(screen.getByRole("button", { name: "Papizza" }));

	await vi.waitFor(() => expect(showErrorToast).toHaveBeenCalledOnce());
	const [{ label, error: shown }] = showErrorToast.mock.lastCall as [
		{ label: string; error: unknown },
	];
	expect(shown).toBe(error);
	return label;
}

describe("the discreet app icon page", () => {
	it("names the app that already holds the chosen name", async () => {
		expect(await chooseAndFailWith({ reason: "nameTaken" })).toBe(
			"An app named Papizza is already in this folder",
		);
	});

	it("says the icon changed when only renaming needs an administrator", async () => {
		expect(await chooseAndFailWith({ reason: "renameNeedsAdmin" })).toBe(
			"The icon changed, but renaming the app needs an administrator account",
		);
	});

	it.each([
		{ reason: "failed", detail: "macOS refused to change the app icon" },
		"unknown disguise papizza",
	])("keeps the general message for %j", async (error) => {
		expect(await chooseAndFailWith(error)).toBe(
			"Couldn’t change the app icon",
		);
	});
});

describe("choosing an icon from the keyboard", () => {
	it("keeps focus on the chosen icon while it applies", async () => {
		const applying = Promise.withResolvers<void>();
		select.mockReturnValue(applying.promise);
		renderPage();
		const papizza = screen.getByRole("button", { name: "Papizza" });
		papizza.focus();

		await fireEvent.click(papizza, { detail: 0 });
		await fireEvent.click(papizza, { detail: 0 });

		expect(select).toHaveBeenCalledOnce();
		expect(document.activeElement).toBe(papizza);
		for (const choice of screen.getAllByRole("button")) {
			expect(choice.getAttribute("aria-disabled")).toBe("true");
			expect(choice.hasAttribute("disabled")).toBe(false);
		}
		applying.resolve();
		await vi.waitFor(() =>
			expect(papizza.getAttribute("aria-disabled")).toBe("false"),
		);
	});
});

describe("the discreet app icon page on iOS", () => {
	it("says where iOS keeps the name and how to hide it", () => {
		host.platform = "ios";
		renderPage();

		expect(
			screen.getByText(
				"The app’s name still shows under the icon, in notifications and in the App Library.",
				{ exact: false },
			),
		).toBeTruthy();
		expect(
			screen
				.getAllByRole("listitem")
				.map((tip) => tip.textContent.trim()),
		).toEqual([
			"Move the app to the Dock, which shows no names.",
			"On iOS 18 or later, turn on large app icons, which show no names: touch and hold the Home Screen, then tap Edit and Customize.",
			"On iOS 18 or later, hide the app: touch and hold its icon, tap Require Face ID, then Hide and Require Face ID.",
		]);
	});

	it("leaves the confirmation to the system alert", async () => {
		host.platform = "ios";
		select.mockResolvedValue(undefined);
		renderPage();

		await fireEvent.click(screen.getByRole("button", { name: "Papizza" }));

		expect(select).toHaveBeenCalledExactlyOnceWith("papizza", {
			resume: null,
		});
		expect(screen.queryByRole("alertdialog")).toBeNull();
	});
});

describe("the discreet app icon page elsewhere", () => {
	it.each(["android", "linux", "macos", "windows"])(
		"offers no tips for hiding the name on %s",
		(platform) => {
			host.platform = platform;
			renderPage();

			expect(screen.queryByRole("list")).toBeNull();
		},
	);
});

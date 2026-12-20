// @vitest-environment jsdom

const PLAY_REVIEWER = 858049792;

import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

const { isPlayBuildMock, keyboardMock, page, signedInMock } = vi.hoisted(() => {
	const page: { route: { id: string | null } } = {
		route: { id: "/(protected)/(navbar)/(root)" },
	};
	return {
		isPlayBuildMock: vi.fn(() => true),
		keyboardMock: vi.fn(() => false),
		signedInMock: vi.fn<() => number | null>(() => PLAY_REVIEWER),
		page,
	};
});

vi.mock("$app/state", () => ({ page }));
vi.mock("#lib/platform/store.ts", () => ({ isPlayBuild: isPlayBuildMock }));
vi.mock("#lib/platform/soft-keyboard.svelte.ts", () => ({
	softKeyboardShrinksPage: keyboardMock,
}));
vi.mock("#lib/api/current-session.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/current-session.ts")>()),
	signedInProfileIdSnapshot: signedInMock,
}));

import ChildSafetyBar from "./ChildSafetyBar.svelte";

const BUTTON = { name: "Report child safety concern" };
const ROOT_ATTRIBUTE = "data-child-safety-bar";

afterEach(() => {
	cleanup();
	isPlayBuildMock.mockReturnValue(true);
	keyboardMock.mockReturnValue(false);
	signedInMock.mockReturnValue(PLAY_REVIEWER);
	page.route.id = "/(protected)/(navbar)/(root)";
});

describe("the child safety bar", () => {
	it("floats above the nav bar for Google Play's reviewers", () => {
		render(ChildSafetyBar);
		expect(screen.getByRole("button", BUTTON)).toBeTruthy();
		expect(document.documentElement.hasAttribute(ROOT_ATTRIBUTE)).toBe(
			true,
		);
	});

	it("gives the room back when it goes away", () => {
		const { unmount } = render(ChildSafetyBar);
		unmount();
		expect(document.documentElement.hasAttribute(ROOT_ATTRIBUTE)).toBe(
			false,
		);
	});

	it("opens the guide with the contact and the standards", async () => {
		render(ChildSafetyBar);
		await fireEvent.click(screen.getByRole("button", BUTTON));
		expect(await screen.findByText("admin@opengrind.org")).toBeTruthy();
		expect(
			screen
				.getByRole("link", { name: /child safety standards/i })
				.getAttribute("href"),
		).toBe("https://opengrind.org/child-safety");
	});

	it("stays away from other Google Play users", () => {
		signedInMock.mockReturnValue(100003);
		render(ChildSafetyBar);
		expect(screen.queryByRole("button", BUTTON)).toBeNull();
		expect(document.documentElement.hasAttribute(ROOT_ATTRIBUTE)).toBe(
			false,
		);
	});

	it("is only in the Google Play build", () => {
		isPlayBuildMock.mockReturnValue(false);
		render(ChildSafetyBar);
		expect(screen.queryByRole("button", BUTTON)).toBeNull();
	});

	it.each([
		"/(protected)/(navbar)/profile/[profileId]",
		"/(protected)/chat/[conversationId]",
	])("leaves %s to its own report button", (routeId) => {
		page.route.id = routeId;
		render(ChildSafetyBar);
		expect(screen.queryByRole("button", BUTTON)).toBeNull();
	});

	it("makes way for the keyboard", () => {
		keyboardMock.mockReturnValue(true);
		render(ChildSafetyBar);
		expect(screen.queryByRole("button", BUTTON)).toBeNull();
		expect(document.documentElement.hasAttribute(ROOT_ATTRIBUTE)).toBe(
			false,
		);
	});
});

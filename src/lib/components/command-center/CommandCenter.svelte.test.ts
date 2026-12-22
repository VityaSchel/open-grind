// @vitest-environment jsdom

import { fireEvent, screen, within } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { slot } from "#lib/i18n/fixtures/dom.ts";
import { PSEUDO_MESSAGE } from "#lib/i18n/fixtures/pseudo-message.ts";
import { setLocale, SOURCE_LOCALE } from "#lib/i18n/index.ts";
import { runBackGestureHandlers } from "#lib/platform/back-gesture-event.svelte.ts";
import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import { commandCenterState } from "./command-center-state.svelte";
import {
	enterQuery,
	expectCommandGroup,
	openCommandCenter,
	openWith,
	option,
	options,
	resetCommandCenter,
	textOf,
	type,
} from "./command-center-test-helpers";

const GO_TO_TOKENS = ["/grid", "/chat", "/taps", "/views", "/right-now"];

function selectedText(): string {
	return textOf(screen.getByRole("option", { selected: true }));
}

function suggestion(prefix: string): HTMLElement {
	const found = options().find((item) =>
		textOf(item).startsWith(`Start with ${prefix} `),
	);
	if (found === undefined) throw new Error(`No ${prefix} suggestion`);
	return found;
}

async function openGoToWithFirstSelected() {
	await openWith("/");
	await vi.waitFor(() => expect(selectedText()).toBe("/grid"));
	await tick();
}

beforeEach(() => {
	runningOn("linux");
});

afterEach(async () => {
	resetCommandCenter();
	resetPlatform();
	await setLocale({ locale: SOURCE_LOCALE });
});

describe("CommandCenter", () => {
	it("closes on Android Back and lets the next one through", async () => {
		runningOn("android");
		openCommandCenter();
		await tick();

		expect(runBackGestureHandlers()).toBe(true);
		expect(commandCenterState.open).toBe(false);
		await tick();
		expect(runBackGestureHandlers()).toBe(false);
	});

	it("prompts for a command and suggests each prefix", () => {
		openCommandCenter();

		expect(screen.getByRole("combobox")).toHaveProperty(
			"placeholder",
			"Type a command…",
		);
		expect(screen.getByRole("listbox").getAttribute("aria-label")).toBe(
			"Suggestions…",
		);
		expectCommandGroup({ name: "Suggestions", value: "suggestions" });
		expect(
			within(slot("command-group")).getAllByRole("option").map(textOf),
		).toEqual([
			"Start with # to open profile by ID",
			"Start with ? to filter Grid",
			"Start with / to quick go to",
			"Start with @ to set location by geohash",
		]);
	});

	it.each(["#", "?", "/", "@"])(
		"types %s into the field when its suggestion is picked",
		async (prefix) => {
			openCommandCenter();

			await fireEvent.click(suggestion(prefix));

			expect(screen.getByRole("combobox")).toHaveProperty(
				"value",
				prefix,
			);
			await vi.waitFor(() =>
				expect(
					screen.queryByRole("group", { name: "Suggestions" }),
				).toBeNull(),
			);
		},
	);

	it("opens the profile ID command from its suggestion", async () => {
		openCommandCenter();

		await fireEvent.click(suggestion("#"));

		await vi.waitFor(() =>
			expect(options().map(textOf)).toEqual([
				"Enter the profile ID to search",
			]),
		);
	});

	it("types the highlighted suggestion's prefix on Enter", async () => {
		openCommandCenter();
		await vi.waitFor(() =>
			expect(selectedText()).toBe(textOf(suggestion("#"))),
		);

		await fireEvent.keyDown(screen.getByRole("combobox"), { key: "Enter" });

		expect(screen.getByRole("combobox")).toHaveProperty("value", "#");
	});

	it.each(["pointerDown", "mouseDown"] as const)(
		"holds the text field's focus on %s over a suggestion",
		async (press) => {
			openCommandCenter();

			const movesFocus = await fireEvent[press](suggestion("?"));

			expect(movesFocus).toBe(false);
		},
	);

	it("reports a query no command matches", async () => {
		openCommandCenter();

		await enterQuery("zz");

		await vi.waitFor(() =>
			expect(textOf(slot("command-empty"))).toBe("Unknown command"),
		);
		expect(options()).toEqual([]);
	});

	it("words the input, suggestions and empty state in the active locale", async () => {
		openCommandCenter();

		await setLocale({ locale: "en-XA" });

		expect(
			screen.getByRole("combobox").getAttribute("placeholder"),
		).toMatch(PSEUDO_MESSAGE);
		expect(screen.getByRole("listbox").getAttribute("aria-label")).toMatch(
			PSEUDO_MESSAGE,
		);
		expectCommandGroup({ name: PSEUDO_MESSAGE, value: "suggestions" });
		expect(options()).toHaveLength(4);
		for (const suggestion of options()) {
			expect(textOf(suggestion)).toMatch(PSEUDO_MESSAGE);
		}

		await enterQuery("zz");

		await vi.waitFor(() =>
			expect(textOf(slot("command-empty"))).toMatch(PSEUDO_MESSAGE),
		);
	});

	it("hints at the profile ID under its heading", async () => {
		await openWith("#");

		expectCommandGroup({
			name: "Open profile by ID…",
			value: "open-profile-by-id",
		});
		expect(options().map(textOf)).toEqual([
			"Enter the profile ID to search",
		]);
		expect(option("#")?.getAttribute("translate")).toBeNull();
	});

	it("shows a typed profile ID as typed, untranslated", async () => {
		await openWith("#100002");

		expect(options().map(textOf)).toEqual(["#100002"]);
		expect(option("#100002")?.getAttribute("translate")).toBe("no");
	});

	it("lists the pages to go to by their untranslated tokens", async () => {
		await openWith("/");

		expectCommandGroup({ name: "Quick go to…", value: "quick-go-to" });
		expect(options().map(textOf)).toEqual(GO_TO_TOKENS);
		for (const token of options()) {
			expect(token.getAttribute("translate")).toBe("no");
		}
	});

	it("words the profile ID and go-to commands in the active locale", async () => {
		await openWith("#");
		await setLocale({ locale: "en-XA" });

		expectCommandGroup({
			name: PSEUDO_MESSAGE,
			value: "open-profile-by-id",
		});
		expect(options().map(textOf)).toEqual([
			expect.stringMatching(PSEUDO_MESSAGE),
		]);

		await type("/");

		expectCommandGroup({ name: PSEUDO_MESSAGE, value: "quick-go-to" });
		expect(options().map(textOf)).toEqual(GO_TO_TOKENS);
	});

	it.each(["macos", "ios"] as const)(
		"leaves Control+J to the text field on %s",
		async (textFieldPlatform) => {
			runningOn(textFieldPlatform);
			await openGoToWithFirstSelected();

			const reachesTextField = await fireEvent.keyDown(
				screen.getByRole("combobox"),
				{ key: "j", ctrlKey: true },
			);

			expect(reachesTextField).toBe(true);
			expect(selectedText()).toBe("/grid");
		},
	);

	it("moves the selection with Control+J on Windows", async () => {
		runningOn("windows");
		await openGoToWithFirstSelected();

		const reachesTextField = await fireEvent.keyDown(
			screen.getByRole("combobox"),
			{ key: "j", ctrlKey: true },
		);

		expect(reachesTextField).toBe(false);
		await vi.waitFor(() => expect(selectedText()).toBe("/chat"));
	});
});

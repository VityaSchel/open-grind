// @vitest-environment jsdom

import { cleanup, render } from "@testing-library/svelte";
import { afterEach, describe, expect, it } from "vitest";

import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import DateField from "./DateField.svelte";

function dateInput(): HTMLInputElement {
	const { container } = render(DateField, {
		props: { label: "Last tested", value: null },
	});
	const input =
		container.querySelector<HTMLInputElement>('input[type="date"]');
	if (input === null) throw new Error("no date input");
	return input;
}

afterEach(() => {
	cleanup();
	resetPlatform();
});

describe("the date field", () => {
	it("drops the native date control's look on iOS so the field fits the screen", () => {
		runningOn("ios");

		expect(dateInput().classList).toContain("appearance-none");
		expect(dateInput().classList).toContain("native-date");
	});

	it("keeps its own caret on Android", () => {
		runningOn("android");

		expect(dateInput().classList).toContain("pe-9");
		expect(dateInput().classList).not.toContain("native-date");
	});

	it("keeps the native control on desktop", () => {
		runningOn("macos");

		expect(dateInput().classList).not.toContain("appearance-none");
	});
});

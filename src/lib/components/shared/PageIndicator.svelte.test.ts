// @vitest-environment jsdom

import { cleanup, render } from "@testing-library/svelte";
import { afterEach, describe, expect, it } from "vitest";

import PageIndicator from "./PageIndicator.svelte";

afterEach(cleanup);

function indicator(): HTMLElement {
	const element = document.querySelector<HTMLElement>(
		'[data-slot="page-indicator"]',
	);
	if (element === null) throw new Error("No page indicator rendered");
	return element;
}

function bullets(): Element[] {
	return [...indicator().children].filter(
		(child) => child.getAttribute("data-slot") !== "page-indicator-current",
	);
}

describe("the dot shape the profile photos use", () => {
	it("keeps every bullet a dot and slides a stretching dot over them", () => {
		render(PageIndicator, { count: 4, position: 1.5 });

		for (const bullet of bullets())
			expect(bullet.classList).toContain("size-2");
		const current = indicator().querySelector<HTMLElement>(
			'[data-slot="page-indicator-current"]',
		);
		expect(current?.style.top).toBe("20px");
		expect(current?.style.height).toBe("20px");
		expect(indicator().getAttribute("aria-hidden")).toBe("true");
		expect(indicator().classList).toContain("scrim");
	});

	it("slides along the row when horizontal and names itself when labelled", () => {
		render(PageIndicator, {
			count: 3,
			position: 2,
			orientation: "horizontal",
			tone: "accent",
			label: "Photo 3 of 3",
		});

		const current = indicator().querySelector<HTMLElement>(
			'[data-slot="page-indicator-current"]',
		);
		expect(current?.style.insetInlineStart).toBe("32px");
		expect(current?.classList).toContain("bg-primary");
		expect(indicator().getAttribute("role")).toBe("img");
		expect(indicator().getAttribute("aria-label")).toBe("Photo 3 of 3");
	});
});

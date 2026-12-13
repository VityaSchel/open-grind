import { describe, expect, it } from "vitest";

import { needsCompactTabs } from "./navbar-tab-fit.ts";

describe("the navbar's tab padding", () => {
	it("stays roomy while every label fits", () => {
		expect(
			needsCompactTabs({
				compact: false,
				labelCut: false,
				freeWidth: 0,
				tabCount: 4,
			}),
		).toBe(false);
	});

	it("turns compact once a label is cut", () => {
		expect(
			needsCompactTabs({
				compact: false,
				labelCut: true,
				freeWidth: 0,
				tabCount: 4,
			}),
		).toBe(true);
	});

	it("stays compact until the bar has room for 4 px more on each side of every tab", () => {
		expect(
			needsCompactTabs({
				compact: true,
				labelCut: false,
				freeWidth: 31,
				tabCount: 4,
			}),
		).toBe(true);
		expect(
			needsCompactTabs({
				compact: true,
				labelCut: false,
				freeWidth: 32,
				tabCount: 4,
			}),
		).toBe(false);
	});

	it("stays compact while labels are cut even at the compact padding", () => {
		expect(
			needsCompactTabs({
				compact: true,
				labelCut: true,
				freeWidth: 0,
				tabCount: 4,
			}),
		).toBe(true);
	});
});

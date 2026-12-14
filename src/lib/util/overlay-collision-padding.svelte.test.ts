import { beforeEach, describe, expect, it, vi } from "vitest";

const { insets, clearance } = vi.hoisted(() => ({
	insets: { top: 0, bottom: 0, left: 0, right: 0 },
	clearance: { top: 0, bottom: 0 },
}));

vi.mock("#lib/util/safe-area.ts", () => ({
	safeArea: {
		get current() {
			return { ...insets };
		},
	},
}));
vi.mock("#lib/util/screen-chrome.svelte.ts", () => ({
	topChromeClearance: () => clearance.top,
	bottomChromeClearance: () => clearance.bottom,
}));

import { overlayCollisionPadding } from "./overlay-collision-padding.svelte.ts";

beforeEach(() => {
	Object.assign(insets, { top: 62, bottom: 34, left: 0, right: 0 });
	Object.assign(clearance, { top: 0, bottom: 0 });
});

describe("the space floating menus keep clear of", () => {
	it("is the safe area on a screen without bars", () => {
		expect(overlayCollisionPadding()).toEqual({
			top: 62,
			bottom: 34,
			left: 0,
			right: 0,
		});
	});

	it("reaches below a top bar with a title and a back button", () => {
		clearance.top = 138;

		expect(overlayCollisionPadding().top).toBe(138);
	});

	it("reaches above the bottom navigation bar", () => {
		clearance.bottom = 96;

		expect(overlayCollisionPadding().bottom).toBe(96);
	});

	it("keeps the safe area when a bar is shorter than it", () => {
		clearance.top = 20;
		clearance.bottom = 10;

		expect(overlayCollisionPadding()).toMatchObject({
			top: 62,
			bottom: 34,
		});
	});
});

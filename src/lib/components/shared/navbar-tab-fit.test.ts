import { describe, expect, it } from "vitest";

import { needsCompactTabs } from "./navbar-tab-fit.ts";

const TAB_COUNT = 4;
const PADDING_GAIN_PX = 32;

describe("the navbar's tab padding", () => {
	it("stays roomy while the bar has free width", () => {
		expect(
			needsCompactTabs({
				compact: false,
				freeWidth: 1,
				tabCount: TAB_COUNT,
			}),
		).toBe(false);
	});

	it("turns compact once the tabs fill the bar", () => {
		expect(
			needsCompactTabs({
				compact: false,
				freeWidth: 0,
				tabCount: TAB_COUNT,
			}),
		).toBe(true);
	});

	it("stays compact until the bar has room for 4 px more on each side of every tab", () => {
		expect(
			needsCompactTabs({
				compact: true,
				freeWidth: 32,
				tabCount: TAB_COUNT,
			}),
		).toBe(true);
		expect(
			needsCompactTabs({
				compact: true,
				freeWidth: 33,
				tabCount: TAB_COUNT,
			}),
		).toBe(false);
	});

	it("settles on one padding at any width instead of switching back and forth", () => {
		const roomyWidth = 286;
		const next = (compact: boolean, room: number) => {
			const wanted = roomyWidth - (compact ? PADDING_GAIN_PX : 0);
			return needsCompactTabs({
				compact,
				freeWidth: room - Math.min(room, wanted),
				tabCount: TAB_COUNT,
			});
		};

		for (let room = 240; room <= 340; room += 1 / 64) {
			for (const start of [false, true]) {
				const settled = next(start, room);
				expect(next(settled, room), `${room} px`).toBe(settled);
			}
		}
	});
});

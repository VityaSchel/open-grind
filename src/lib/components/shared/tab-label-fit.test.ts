import { describe, expect, it } from "vitest";

import { fitTabLabels } from "./tab-label-fit.svelte";

const labelWidths = [50, 70, 60, 40];
const ROOMY = 220 + 4 * 26;
const TIGHT = 220 + 4 * 10;

describe("fitTabLabels", () => {
	it.each([
		{ room: ROOMY, fit: "usual" },
		{ room: ROOMY - 1, fit: "tight" },
		{ room: TIGHT, fit: "tight" },
		{ room: TIGHT - 1, fit: "currentOnly" },
	])("gives enlarged labels $fit in $room px", ({ room, fit }) => {
		expect(fitTabLabels({ textScale: 1.3, labelWidths, room })).toBe(fit);
	});

	it("never touches labels at the usual text size, however narrow", () => {
		expect(fitTabLabels({ textScale: 1, labelWidths, room: 10 })).toBe(
			"usual",
		);
	});
});

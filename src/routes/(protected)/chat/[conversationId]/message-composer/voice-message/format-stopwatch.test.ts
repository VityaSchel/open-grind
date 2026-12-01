// @vitest-environment node

import { describe, expect, it } from "vitest";

import { formatStopwatch } from "./format-stopwatch";

describe("formatStopwatch", () => {
	it.each([
		{ elapsedMs: 0, reads: "0:00,0" },
		{ elapsedMs: 99, reads: "0:00,0" },
		{ elapsedMs: 100, reads: "0:00,1" },
		{ elapsedMs: 999, reads: "0:00,9" },
		{ elapsedMs: 1_000, reads: "0:01,0" },
		{ elapsedMs: 9_950, reads: "0:09,9" },
		{ elapsedMs: 59_999, reads: "0:59,9" },
		{ elapsedMs: 60_000, reads: "1:00,0" },
		{ elapsedMs: 61_340, reads: "1:01,3" },
		{ elapsedMs: 600_000, reads: "10:00,0" },
		{ elapsedMs: 3_600_000, reads: "60:00,0" },
	])("shows $elapsedMs ms as $reads", ({ elapsedMs, reads }) => {
		expect(formatStopwatch(elapsedMs)).toBe(reads);
	});

	it("floors a fractional millisecond count", () => {
		expect(formatStopwatch(199.999)).toBe("0:00,1");
	});

	it("never goes below zero", () => {
		expect(formatStopwatch(-1)).toBe("0:00,0");
		expect(formatStopwatch(-61_340)).toBe("0:00,0");
	});
});

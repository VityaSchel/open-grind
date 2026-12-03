import { describe, expect, it } from "vitest";

import { estimateCreationTime } from "./creation-estimate";

const FAR_FUTURE = Date.parse("2100-01-01");

function estimate(profileId: number): string {
	return new Date(
		estimateCreationTime({ profileId, now: FAR_FUTURE }),
	).toISOString();
}

describe("estimateCreationTime", () => {
	it("returns the known creation time of a known profile ID", () => {
		expect(estimate(0)).toBe("2009-04-01T05:20:00.000Z");
		expect(estimate(744_008_000)).toBe("2025-03-10T00:00:00.000Z");
		expect(estimate(939_737_202)).toBe("2026-11-15T21:25:06.933Z");
	});

	it("interpolates linearly between the nearest known profile IDs", () => {
		expect(estimate((937_213_782 + 937_496_644) / 2)).toBe(
			"2026-11-08T12:00:00.000Z",
		);
	});

	it("extrapolates past the newest known profile ID at its segment's rate", () => {
		const newest = Date.parse("2026-11-15T21:25:06.933Z");
		const segmentMs = newest - Date.parse("2026-11-09");
		const segmentIds = 939_737_202 - 937_496_644;

		expect(estimate(939_737_202 + segmentIds)).toBe(
			new Date(newest + segmentMs).toISOString(),
		);
	});

	it("never estimates a creation time after now", () => {
		const now = Date.parse("2026-11-16");

		expect(estimateCreationTime({ profileId: 2_000_000_000, now })).toBe(
			now,
		);
	});

	it("never estimates an earlier time for a higher profile ID", () => {
		const times = Array.from({ length: 4001 }, (_, step) =>
			estimateCreationTime({
				profileId: step * 250_000,
				now: FAR_FUTURE,
			}),
		);

		expect(times).toEqual(times.toSorted((a, b) => a - b));
	});
});

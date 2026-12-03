import { describe, expect, it } from "vitest";

import {
	outlineThrough,
	type Ripple,
	ripplePresence,
	type Spot,
	UNITS_PER_RADIUS,
	VoiceRipples,
} from "./voice-ripples";

const layers = [
	{
		layer: "outer",
		pointCount: 12,
		nearest: 1.22,
		farthest: 1.395,
		silentScale: 0.878,
		riseMs: 205,
		fallMs: 275,
	},
	{
		layer: "inner",
		pointCount: 11,
		nearest: 1.15,
		farthest: 1.37,
		silentScale: 0.926,
		riseMs: 320,
		fallMs: 375,
	},
] as const;

type Layer = (typeof layers)[number];

const NEARLY_ONE = 1 - 2 ** -32;
const ROUNDING = 0.001;
const SPREAD = 0.05;
const SAMPLES = 8;

function randomNumbers(seed: number) {
	let state = seed;
	return () => {
		state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
		return state / 2 ** 32;
	};
}

function seeded(seed: number) {
	return new VoiceRipples({ random: randomNumbers(seed) });
}

function dialed(value: number) {
	const dial = { value };
	return { dial, ripples: new VoiceRipples({ random: () => dial.value }) };
}

function run({
	ripples,
	ms,
	stepMs = 5,
	loudness = 0,
}: {
	ripples: VoiceRipples;
	ms: number;
	stepMs?: number;
	loudness?: number;
}) {
	for (let left = ms; left > 1e-9; left -= stepMs)
		ripples.advance({ elapsedMs: Math.min(stepMs, left), loudness });
}

function curvesOf(path: string) {
	const numbers = path.match(/-?\d+/g)!.map(Number);
	const at = (index: number) => ({
		x: numbers[index]! / UNITS_PER_RADIUS,
		y: numbers[index + 1]! / UNITS_PER_RADIUS,
	});
	return Array.from({ length: (numbers.length - 2) / 6 }, (_, index) => ({
		start: at(index * 6),
		leaving: at(index * 6 + 2),
		arriving: at(index * 6 + 4),
		end: at(index * 6 + 6),
	}));
}

function outlineOf(path: string) {
	return curvesOf(path).flatMap(({ start, leaving, arriving, end }) =>
		Array.from({ length: SAMPLES }, (_, sample) => {
			const t = sample / SAMPLES;
			const along = (axis: "x" | "y") =>
				start[axis] * (1 - t) ** 3 +
				leaving[axis] * 3 * t * (1 - t) ** 2 +
				arriving[axis] * 3 * t ** 2 * (1 - t) +
				end[axis] * t ** 3;
			return { x: along("x"), y: along("y") };
		}),
	);
}

function reachesOf({ path, scale = 1 }: { path: string; scale?: number }) {
	return outlineOf(path).map(({ x, y }) => Math.hypot(x, y) * scale);
}

function spotsOf(ripple: Ripple) {
	const curves = curvesOf(ripple.path);
	const sector = (2 * Math.PI) / curves.length;
	return curves.map(({ start: { x, y } }, index) => {
		const turns = (Math.atan2(y, x) - index * sector) / (2 * Math.PI);
		return {
			distance: Math.hypot(x, y),
			offset: (turns - Math.round(turns)) * curves.length,
		};
	});
}

function sharesOf({ ripple, at }: { ripple: Ripple; at: Layer }) {
	return spotsOf(ripple).map(({ distance, offset }) => ({
		distance: (distance - at.nearest) / (at.farthest - at.nearest),
		offset: (offset + SPREAD) / (2 * SPREAD),
	}));
}

const mean = (numbers: number[]) =>
	numbers.reduce((sum, number) => sum + number, 0) / numbers.length;

function levelOf({ ripples, at }: { ripples: VoiceRipples; at: Layer }) {
	return (ripples[at.layer].scale - at.silentScale) / 0.8;
}

function nextLeg({
	at,
	pace,
	loudness,
}: {
	at: Layer;
	pace: "slowest" | "quickest";
	loudness: number;
}) {
	const [before, after] =
		pace === "slowest" ? [NEARLY_ONE, 0] : [0, NEARLY_ONE];
	const { dial, ripples } = dialed(before);
	run({ ripples, ms: 1500, loudness });
	dial.value = after;
	const taken = { distance: [] as number[], offset: [] as number[] };
	for (let ms = 0; ms < 3000; ms++) {
		run({ ripples, ms: 1, stepMs: 1, loudness });
		const shares = sharesOf({ ripple: ripples[at.layer], at });
		for (const key of ["distance", "offset"] as const)
			taken[key].push(
				Math.abs(mean(shares.map((share) => share[key])) - before),
			);
	}
	const reached = (key: keyof typeof taken) => (share: number) =>
		taken[key].findIndex((passed) => passed >= share);
	const distance = reached("distance");
	const offset = reached("offset");
	return {
		ms: (distance(0.9) - distance(0.1)) / 0.8,
		halfwayMs: (distance(0.5) - distance(0.1)) / 0.4,
		offsetMs: (offset(0.9) - offset(0.1)) / 0.8,
		startsTogether: Math.abs(offset(0.1) - distance(0.1)),
	};
}

describe.each(layers)("the $layer layer's points", (at) => {
	it("are joined by one closed curve", () => {
		const { path } = seeded(1)[at.layer];
		const curves = curvesOf(path);

		expect(path).toMatch(/^M-?\d+ -?\d+(C(-?\d+ ){5}-?\d+)+Z$/);
		expect(curves).toHaveLength(at.pointCount);
		expect(curves.at(-1)!.end).toEqual(curves[0]!.start);
	});

	it("start at evenly likely places around their even positions", () => {
		const random = randomNumbers(7);
		const drawn = Array.from({ length: 400 }, () => {
			const ripple = new VoiceRipples({ random })[at.layer];
			return sharesOf({ ripple, at });
		}).flat();

		for (const key of ["distance", "offset"] as const) {
			const shares = drawn.map((share) => share[key]);
			expect(Math.min(...shares)).toBeGreaterThan(-0.02);
			expect(Math.max(...shares)).toBeLessThan(1.02);
			for (const fifth of [0, 1, 2, 3, 4]) {
				const inside = shares.filter(
					(share) => share * 5 >= fifth && share * 5 < fifth + 1,
				);
				expect(inside.length / shares.length).toBeGreaterThan(0.17);
				expect(inside.length / shares.length).toBeLessThan(0.23);
			}
		}
	});

	it("stay within their distances and directions wherever they go", () => {
		const ripples = seeded(11);
		const spots = Array.from({ length: 600 }, () => {
			run({ ripples, ms: 20, loudness: 1 });
			return spotsOf(ripples[at.layer]);
		}).flat();
		const distances = spots.map(({ distance }) => distance);
		const offsets = spots.map(({ offset }) => offset);

		expect(Math.min(...distances)).toBeGreaterThan(at.nearest - ROUNDING);
		expect(Math.max(...distances)).toBeLessThan(at.farthest + ROUNDING);
		expect(Math.min(...offsets)).toBeGreaterThan(-SPREAD - 0.002);
		expect(Math.max(...offsets)).toBeLessThan(SPREAD + 0.002);
	});

	it("set off for new places again and again", () => {
		const ripples = seeded(13);
		const places = Array.from({ length: 20 }, () => {
			run({ ripples, ms: 1000 });
			return ripples[at.layer].path;
		});

		expect(new Set(places).size).toBe(20);
	});

	it.each([
		{ loudness: 0, pace: "slowest", ms: 1000 / (1.02 * 0.8) },
		{ loudness: 0, pace: "quickest", ms: 1000 / (1.2 * 0.8) },
		{ loudness: 0.5, pace: "slowest", ms: 1000 / (1.02 * 4.9) },
		{ loudness: 0.5, pace: "quickest", ms: 1000 / (1.2 * 4.9) },
		{ loudness: 1, pace: "slowest", ms: 1000 / (1.02 * 9) },
		{ loudness: 1, pace: "quickest", ms: 1000 / (1.2 * 9) },
	] as const)(
		"cover the $pace leg evenly and in its time at loudness $loudness",
		({ loudness, pace, ms }) => {
			const leg = nextLeg({ at, pace, loudness });
			const tolerance = 2 + ms * 0.01;

			expect(Math.abs(leg.ms - ms)).toBeLessThan(tolerance);
			expect(Math.abs(leg.halfwayMs - ms)).toBeLessThan(2 * tolerance);
			expect(Math.abs(leg.offsetMs - ms)).toBeLessThan(2 * tolerance);
			expect(leg.startsTogether).toBeLessThan(tolerance);
		},
	);

	it("arrive at moments of their own", () => {
		const steps = 260;
		const straightSteps = 190;
		const ripples = seeded(17);
		const walks = Array.from({ length: steps }, () => {
			const spots = spotsOf(ripples[at.layer]);
			run({ ripples, ms: 5 });
			return spots.map(({ distance }) => distance);
		});
		const turns = walks[0]!
			.map((first, point) => {
				const perStep =
					(walks[straightSteps]![point]! - first) / straightSteps;
				return walks.findIndex(
					(walk, step) =>
						Math.abs(walk[point]! - first - perStep * step) > 0.004,
				);
			})
			.filter((step) => step !== -1)
			.map((step) => step * 5);

		expect(turns.length).toBeGreaterThan(at.pointCount * 0.6);
		expect(Math.min(...turns)).toBeGreaterThan(1000 / (1.2 * 0.8));
		expect(Math.max(...turns)).toBeLessThan(1300);
		expect(Math.max(...turns) - Math.min(...turns)).toBeGreaterThan(80);
	});

	it("never jump, even while the voice is loudest", () => {
		const ripples = seeded(19);
		run({ ripples, ms: 400, loudness: 1 });
		let before = outlineOf(ripples[at.layer].path);
		let farthestMove = 0;
		for (let step = 0; step < 2000; step++) {
			run({ ripples, ms: 8, stepMs: 8, loudness: 1 });
			const outline = outlineOf(ripples[at.layer].path);
			for (const [index, { x, y }] of outline.entries())
				farthestMove = Math.max(
					farthestMove,
					Math.hypot(x - before[index]!.x, y - before[index]!.y),
				);
			before = outline;
		}

		expect(farthestMove).toBeGreaterThan(0.01);
		expect(farthestMove).toBeLessThan(0.03);
	});
});

describe.each(layers)("the $layer layer's size", (at) => {
	function seenAt(loudness: number) {
		const ripples = seeded(23);
		run({ ripples, ms: 400, loudness });
		const reaches = Array.from({ length: 300 }, () => {
			run({ ripples, ms: 100, loudness });
			return reachesOf(ripples[at.layer]);
		}).flat();
		return { reaches, scale: ripples[at.layer].scale };
	}

	it("peeks out a little in silence", () => {
		const { reaches, scale } = seenAt(0);

		expect(scale).toBe(at.silentScale);
		expect(Math.min(...reaches)).toBeGreaterThan(1.06);
		expect(Math.min(...reaches)).toBeLessThan(1.1);
		expect(Math.max(...reaches)).toBeGreaterThan(1.2);
		expect(Math.max(...reaches)).toBeLessThan(1.27);
	});

	it("reaches a bit over twice the button at full loudness", () => {
		const { reaches, scale } = seenAt(1);

		expect(scale).toBeCloseTo(at.silentScale + 0.8, 9);
		expect(Math.min(...reaches)).toBeGreaterThan(1.97);
		expect(Math.max(...reaches)).toBeGreaterThan(2.25);
		expect(Math.max(...reaches)).toBeLessThan(2.38);
	});

	it.each([1, 5, 16])(
		"rises in exactly its time at a constant rate in %i ms steps",
		(stepMs) => {
			for (const share of [0.25, 0.5, 0.75, 0.96, 1, 3]) {
				const ripples = seeded(1);
				run({ ripples, ms: at.riseMs * share, stepMs, loudness: 0.8 });
				const level = 0.8 * Math.min(share, 1);
				expect(levelOf({ ripples, at })).toBeCloseTo(level, 9);
			}
		},
	);

	it("falls in exactly its time at a constant rate", () => {
		for (const share of [0.25, 0.5, 0.75, 0.96, 1, 3]) {
			const ripples = seeded(1);
			run({ ripples, ms: 1000, loudness: 1 });
			run({ ripples, ms: at.fallMs * share, loudness: 0.2 });
			const level = 1 - 0.8 * Math.min(share, 1);
			expect(levelOf({ ripples, at })).toBeCloseTo(level, 9);
		}
	});

	it("takes the full time again from where a new loudness finds it", () => {
		const ripples = seeded(1);
		run({ ripples, ms: at.riseMs / 2, loudness: 1 });
		run({ ripples, ms: at.riseMs / 2, loudness: 0.8 });
		expect(levelOf({ ripples, at })).toBeCloseTo(0.65, 9);

		run({ ripples, ms: at.fallMs / 2, loudness: 0.05 });
		expect(levelOf({ ripples, at })).toBeCloseTo(0.35, 9);
		run({ ripples, ms: at.riseMs / 2, loudness: 0.45 });
		expect(levelOf({ ripples, at })).toBeCloseTo(0.4, 9);
	});

	it("never passes the loudness it moves to", () => {
		const random = randomNumbers(5);
		const ripples = seeded(5);
		let level = 0;
		let passedBy = 0;
		for (let update = 0; update < 2000; update++) {
			const loudness = random();
			const heldMs = 20 + random() * 500;
			const stepMs = 1 + random() * 60;
			for (let ms = 0; ms < heldMs; ms += stepMs) {
				ripples.advance({ elapsedMs: stepMs, loudness });
				const next = levelOf({ ripples, at });
				passedBy = Math.max(
					passedBy,
					Math.min(level, loudness) - next,
					next - Math.max(level, loudness),
				);
				level = next;
			}
		}

		expect(level).toBeGreaterThan(0);
		expect(passedBy).toBeLessThan(1e-9);
	});

	it("takes loudness beyond its range for the end of it", () => {
		const ripples = seeded(1);
		run({ ripples, ms: 1000, loudness: 7 });
		expect(levelOf({ ripples, at })).toBeCloseTo(1, 9);
		run({ ripples, ms: 1000, loudness: -7 });
		expect(levelOf({ ripples, at })).toBeCloseTo(0, 9);
	});
});

it("lets the outer layer answer the voice before the inner one", () => {
	const ripples = seeded(1);
	const [outer, inner] = layers;

	run({ ripples, ms: 100, loudness: 1 });
	expect(levelOf({ ripples, at: outer })).toBeGreaterThan(
		levelOf({ ripples, at: inner }) + 0.1,
	);
	run({ ripples, ms: 1000, loudness: 1 });
	run({ ripples, ms: 100, loudness: 0 });
	expect(levelOf({ ripples, at: outer })).toBeLessThan(
		levelOf({ ripples, at: inner }) - 0.05,
	);
});

describe.each(layers)("time in the $layer layer", (at) => {
	function expectSame({ left, right }: { left: Ripple; right: Ripple }) {
		expect(left.scale).toBeCloseTo(right.scale, 9);
		const others = spotsOf(right);
		for (const [index, { distance, offset }] of spotsOf(left).entries()) {
			const other = others[index]!;
			expect(Math.abs(distance - other.distance)).toBeLessThan(ROUNDING);
			expect(Math.abs(offset - other.offset)).toBeLessThan(0.004);
		}
	}

	it.each([1, 7, 50])(
		"moves in %i ms steps as in one of 100 ms",
		(stepMs) => {
			const loudness = [0, 0.3, 0.1, 0.02];
			const smooth = seeded(31);
			const coarse = seeded(31);
			const start = coarse[at.layer].path;

			for (const held of loudness) {
				run({ ripples: smooth, ms: 100, stepMs, loudness: held });
				run({ ripples: coarse, ms: 100, stepMs: 100, loudness: held });
				expectSame({ left: smooth[at.layer], right: coarse[at.layer] });
			}

			expect(coarse[at.layer].path).not.toBe(start);
		},
	);

	it.each([1, 7, 50])(
		"is not lost in %i ms steps when legs end in the middle of one",
		(stepMs) => {
			const draws = randomNumbers(37);
			const smooth = dialed(0.3);
			const coarse = dialed(0.3);

			for (let time = 0; time < 200; time++) {
				const loudness = draws();
				smooth.dial.value = coarse.dial.value = draws();
				run({ ripples: smooth.ripples, ms: 100, stepMs, loudness });
				coarse.ripples.advance({ elapsedMs: 100, loudness });
				expectSame({
					left: smooth.ripples[at.layer],
					right: coarse.ripples[at.layer],
				});
			}
		},
	);

	it("resumes after a freeze as if it had lasted 100 ms", () => {
		const frozen = seeded(41);
		const awake = seeded(41);
		const start = frozen[at.layer].path;

		frozen.advance({ elapsedMs: 60_000, loudness: 0.5 });
		awake.advance({ elapsedMs: 100, loudness: 0.5 });

		expect(frozen[at.layer].path).toBe(awake[at.layer].path);
		expect(frozen[at.layer].scale).toBe(awake[at.layer].scale);
		expect(frozen[at.layer].path).not.toBe(start);
	});

	it.each([0, -40])("stands still over a step of %i ms", (elapsedMs) => {
		const ripples = seeded(43);
		run({ ripples, ms: 100, loudness: 0.5 });
		const { path, scale } = ripples[at.layer];

		ripples.advance({ elapsedMs, loudness: 1 });

		expect(ripples[at.layer].path).toBe(path);
		expect(ripples[at.layer].scale).toBe(scale);
	});
});

describe.each(layers)("an outline through $pointCount points", (at) => {
	const sector = (2 * Math.PI) / at.pointCount;
	const around = (spotAt: (index: number) => Partial<Spot>): Spot[] =>
		Array.from({ length: at.pointCount }, (_, index) => ({
			angle: index * sector,
			distance: 1.3,
			...spotAt(index),
		}));

	it.each(["even", "uneven", "opposite"] as const)(
		"is a circle when the distances are equal and the directions %s",
		(directions) => {
			const random = randomNumbers(47);
			const reaches = Array.from({ length: 100 }, () => {
				const spots = around((index) => {
					const shift = {
						even: 0,
						uneven: random() * 2 - 1,
						opposite: (index % 2) * 2 - 1,
					}[directions];
					return { angle: (index + shift * SPREAD) * sector };
				});
				return reachesOf({ path: outlineThrough(spots) });
			}).flat();

			expect(Math.min(...reaches) / 1.3).toBeGreaterThan(0.998);
			expect(Math.max(...reaches) / 1.3).toBeLessThan(1.002);
		},
	);

	it("has no corners and stays between its nearest and farthest points", () => {
		const random = randomNumbers(53);
		for (let time = 0; time < 100; time++) {
			const spots = around((index) => ({
				angle: (index + (random() * 2 - 1) * SPREAD) * sector,
				distance: at.nearest + (at.farthest - at.nearest) * random(),
			}));
			const distances = spots.map(({ distance }) => distance);
			const path = outlineThrough(spots);
			const reaches = reachesOf({ path });
			const curves = curvesOf(path);
			const bends = curves.map(({ start, leaving }, index) => {
				const { arriving } = curves.at(index - 1)!;
				const comes = Math.atan2(
					start.y - arriving.y,
					start.x - arriving.x,
				);
				const goes = Math.atan2(
					leaving.y - start.y,
					leaving.x - start.x,
				);
				return Math.cos(comes - goes);
			});

			expect(Math.min(...reaches)).toBeGreaterThan(
				Math.min(...distances) - 0.002,
			);
			expect(Math.max(...reaches)).toBeLessThan(
				Math.max(...distances) + 0.002,
			);
			expect(Math.min(...bends)).toBeGreaterThan(0.9999);
		}
	});

	it("passes smoothly through a slope instead of flattening at every point", () => {
		const path = outlineThrough(
			around((index) => ({ distance: 1.2 + 0.02 * index })),
		);
		const { start, leaving } = curvesOf(path)[3]!;
		const reach = (spot: { x: number; y: number }) =>
			spot.x * start.x + spot.y * start.y;

		expect(reach(leaving) / reach(start)).toBeGreaterThan(1.003);
	});
});

describe("the presence of the ripples", () => {
	const settled = { shownMs: 400, leavingMs: 0, drag: 0 };

	it("grows from nothing within 400 ms, slower and slower", () => {
		const at = (shownMs: number) => ripplePresence({ ...settled, shownMs });
		const gains = [0, 100, 200, 300].map((ms) => at(ms + 100) - at(ms));

		expect([0, 400, 5000].map(at)).toEqual([0, 1, 1]);
		expect(gains[0]).toBeGreaterThan(0.4);
		expect(gains.at(-1)).toBeGreaterThan(0);
		expect(gains).toEqual(gains.toSorted((a, b) => b - a));
		expect(new Set(gains).size).toBe(gains.length);
	});

	it.each([
		{ drag: 0, presence: 1 },
		{ drag: 0.15, presence: 1 },
		{ drag: 0.3, presence: 1 },
		{ drag: 0.475, presence: 0.75 },
		{ drag: 0.65, presence: 0.5 },
		{ drag: 0.825, presence: 0.25 },
		{ drag: 1, presence: 0 },
		{ drag: 1.2, presence: 0 },
	])("is $presence at a slide of $drag", ({ drag, presence }) => {
		expect(ripplePresence({ ...settled, drag })).toBeCloseTo(presence, 9);
	});

	it.each([
		{ leavingMs: 0, presence: 1 },
		{ leavingMs: 25, presence: 0.75 },
		{ leavingMs: 50, presence: 0.5 },
		{ leavingMs: 100, presence: 0 },
		{ leavingMs: 130, presence: 0 },
	])(
		"is $presence $leavingMs ms after leaving",
		({ leavingMs, presence }) => {
			expect(ripplePresence({ ...settled, leavingMs })).toBeCloseTo(
				presence,
				9,
			);
		},
	);

	it("combines growing, sliding and leaving", () => {
		const halfway = { shownMs: 200, leavingMs: 50, drag: 0.65 };

		expect(ripplePresence(halfway)).toBeCloseTo(0.875 * 0.5 * 0.5, 9);
	});
});

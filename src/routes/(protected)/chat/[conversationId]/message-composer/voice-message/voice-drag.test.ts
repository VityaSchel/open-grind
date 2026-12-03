import { describe, expect, it } from "vitest";

import {
	AXIS_RETURN_PX,
	AXIS_SLOP_PX,
	CANCEL_DRAG_PX,
	CANCEL_TRAVEL_PX,
	LOCK_DRAG_PX,
	VoiceDrag,
} from "./voice-drag";

type Place = readonly [aside: number, up: number];

const STEP_PX = 4;

const directions = [
	{ direction: "ltr", towardStart: -1 },
	{ direction: "rtl", towardStart: 1 },
] as const;

function press(towardStart: 1 | -1 = -1) {
	const landing = { x: 330, y: 700 };
	const drag = new VoiceDrag({ landing, towardStart });
	let finger: Place = [0, 0];
	const jump = (place: Place) => {
		finger = place;
		drag.moveTo({
			x: landing.x + place[0] * towardStart,
			y: landing.y - place[1],
		});
		return drag.reached;
	};
	const walk = (...places: Place[]) => {
		for (const [aside, up] of places) {
			const [fromAside, fromUp] = finger;
			const steps = Math.max(
				1,
				Math.ceil(Math.hypot(aside - fromAside, up - fromUp) / STEP_PX),
			);
			for (let step = 1; step <= steps; step++) {
				const reached = jump([
					fromAside + ((aside - fromAside) * step) / steps,
					fromUp + ((up - fromUp) * step) / steps,
				]);
				if (reached !== null) return reached;
			}
		}
		return null;
	};
	return { drag, jump, walk };
}

function randomNumbers(seed: number) {
	let state = seed;
	return () => {
		state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
		return state / 2 ** 32;
	};
}

describe.each(directions)("a drag in $direction", ({ towardStart }) => {
	it("cancels 200px toward the start and locks 60px up", () => {
		expect(press(towardStart).walk([CANCEL_DRAG_PX - 1, 0])).toBeNull();
		expect(press(towardStart).walk([CANCEL_DRAG_PX, 0])).toBe("cancel");
		expect(press(towardStart).walk([0, LOCK_DRAG_PX - 1])).toBeNull();
		expect(press(towardStart).walk([0, LOCK_DRAG_PX])).toBe("lock");
	});

	it("cancels after going up, down and then sideways", () => {
		expect(
			press(towardStart).walk([0, 50], [0, 5], [CANCEL_DRAG_PX, 5]),
		).toBe("cancel");
	});

	it("locks after going sideways, back and then up", () => {
		expect(
			press(towardStart).walk([60, 0], [0, 0], [0, LOCK_DRAG_PX]),
		).toBe("lock");
	});
});

describe("a rise", () => {
	it("counts from the start, however low the finger sank before", () => {
		const { drag, walk } = press();

		walk([0, -70], [0, AXIS_SLOP_PX]);
		expect(drag.lockProgress).toBe(0);
		walk([0, 40]);
		expect(drag.lockProgress).toBeCloseTo(0.5, 5);
		expect(walk([0, LOCK_DRAG_PX - 1])).toBeNull();
		expect(walk([0, LOCK_DRAG_PX])).toBe("lock");
	});

	it("is told from the first pixel up to where it locks", () => {
		const { drag, jump } = press();
		const rises = [-30, 0, 1, AXIS_SLOP_PX, 40, 59, 160].map((up) => {
			jump([0, up]);
			return drag.risePx;
		});

		expect(rises).toEqual([0, 0, 1, AXIS_SLOP_PX, 40, 59, LOCK_DRAG_PX]);
	});

	it("is no progress toward a lock while the finger slides", () => {
		const { drag, walk } = press();

		walk([60, 0], [60, 80]);

		expect(drag.sliding).toBe(true);
		expect(drag.lockProgress).toBe(0);
	});
});

describe("giving up the lock", () => {
	it.each([20, 18, 15, 10, 0])(
		"lets a rising thumb slide away from %ipx above the start",
		(low) => {
			for (const degrees of [0, 6, 15, 30, 40]) {
				const rise = Math.tan((degrees * Math.PI) / 180) * 220;
				expect(
					press().walk([0, 50], [0, low], [220, low + rise]),
					`${degrees} degrees`,
				).toBe("cancel");
			}
		},
	);

	it("lets a finger slide away that trembles around the height it gave up at", () => {
		for (let seed = 1; seed <= 200; seed++) {
			const random = randomNumbers(seed);
			const { jump, walk } = press();
			walk([0, 50], [0, AXIS_SLOP_PX]);
			let reached = null;
			for (let aside = 0; aside <= 250 && reached === null; aside += 4)
				reached = jump([aside, AXIS_SLOP_PX + (random() - 0.5) * 6]);
			expect(reached, `seed ${seed}`).toBe("cancel");
		}
	});

	it("needs the finger back down, so that a lock on its way stays one", () => {
		const { drag, walk } = press();

		expect(walk([0, 50], [CANCEL_DRAG_PX + 50, 50])).toBeNull();

		expect(drag.sliding).toBe(false);
		expect(drag.dragPx).toBe(0);
	});

	it.each([
		{ screen: 320, drifted: 100 },
		{ screen: 360, drifted: 150 },
		{ screen: 393, drifted: 180 },
		{ screen: 360, drifted: 250 },
	])(
		"can still cancel on a $screen px screen after drifting $drifted px while up",
		({ screen, drifted }) => {
			const edge = screen - 30;

			expect(
				press().walk([0, 30], [drifted, 30], [drifted, 5], [edge, 5]),
			).toBe("cancel");
		},
	);

	it("takes a real slide to cancel, however far the finger drifted while up", () => {
		const { walk } = press();

		expect(walk([0, 30], [190, 30], [190, 5], [190 + 79, 5])).toBeNull();
		expect(walk([190 + 80, 5])).toBe("cancel");
	});
});

describe("coming back to where it started", () => {
	const wanders: Place[][] = [
		[
			[0, 50],
			[120, 50],
			[120, 10],
		],
		[
			[0, 50],
			[140, 50],
			[140, 10],
		],
		[
			[80, 0],
			[80, -70],
			[0, -70],
		],
		[
			[60, 0],
			[60, 80],
			[0, 80],
		],
		[
			[0, 40],
			[90, 40],
			[90, 0],
			[140, 0],
		],
	];

	it.each(wanders)("restores both distances after %j", (...wander) => {
		const locking = press();
		locking.walk(...wander, [0, 0]);
		expect(locking.walk([0, LOCK_DRAG_PX - 1])).toBeNull();
		expect(locking.drag.lockProgress).toBeGreaterThan(0.9);
		expect(locking.walk([0, LOCK_DRAG_PX])).toBe("lock");

		const canceling = press();
		canceling.walk(...wander, [0, 0]);
		expect(canceling.walk([CANCEL_DRAG_PX - 1, 0])).toBeNull();
		expect(canceling.drag.dragPx).toBeCloseTo(CANCEL_TRAVEL_PX - 1, 5);
		expect(canceling.walk([CANCEL_DRAG_PX, 0])).toBe("cancel");
	});

	it("takes a whole lock's way up again from where it came back", () => {
		const { walk } = press();

		expect(
			walk([60, 0], [60, 40], [0, 40], [0, 40 + LOCK_DRAG_PX - 1]),
		).toBeNull();
		expect(walk([0, 40 + LOCK_DRAG_PX])).toBe("lock");
	});

	it("never locks a finger that came back high without rising further", () => {
		const { drag, walk } = press();

		expect(walk([60, 0], [60, 95], [0, 95], [0, 110])).toBeNull();
		expect(drag.lockProgress).toBe(0);
	});
});

describe("a slide", () => {
	it("is over only once the finger is well back", () => {
		const { drag, walk } = press();

		walk([AXIS_SLOP_PX + 1, 0]);
		expect(drag.sliding).toBe(true);
		walk([AXIS_RETURN_PX + 1, 0]);
		expect(drag.sliding).toBe(true);
		walk([AXIS_RETURN_PX, 0]);

		expect(drag.sliding).toBe(false);
	});

	it("follows a finger that moves in one coarse event by what it moved", () => {
		const { drag, walk, jump } = press();
		walk([0, 50]);

		jump([80, 10]);

		expect(drag.dragPx).toBe(80 - AXIS_SLOP_PX);
	});
});

describe("any path", () => {
	it("moves the circle by no more than the finger moved, and never gets stuck", () => {
		for (let seed = 1; seed <= 1500; seed++) {
			const random = randomNumbers(seed);
			const { drag, jump, walk } = press();
			let place: Place = [0, 0];
			let reached: string | null = null;
			for (let event = 0; event < 40 && reached === null; event++) {
				const next: Place = [
					Math.min(
						Math.max(place[0] + (random() - 0.5) * 90, -30),
						240,
					),
					Math.min(
						Math.max(place[1] + (random() - 0.5) * 90, -80),
						260,
					),
				];
				const before = drag.dragPx;
				reached = jump(next);
				expect(
					Math.abs(drag.dragPx - before) -
						Math.abs(next[0] - place[0]),
					`seed ${seed}`,
				).toBeLessThan(1e-9);
				place = next;
			}
			if (reached !== null) continue;
			const way = seed % 2 === 0 ? "lock" : "cancel";
			const last: Place =
				way === "lock" ? [0, LOCK_DRAG_PX] : [CANCEL_DRAG_PX, 0];
			const onTheWayBack = walk([0, 0]);
			expect(onTheWayBack ?? walk(last), `seed ${seed}`).toBe(
				onTheWayBack ?? way,
			);
		}
	});
});

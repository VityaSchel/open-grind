// @vitest-environment jsdom

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { recorderLook } from "./recorder-geometry";
import {
	AXIS_RETURN_PX,
	AXIS_SLOP_PX,
	CANCEL_DRAG_PX,
	LOCK_DRAG_PX,
} from "./voice-drag";
import { fingerOn, fire, held, setup } from "./voice-gesture-test-helpers";
import { HOLD_MS } from "./voice-gesture.svelte";

beforeEach(() => {
	vi.useFakeTimers();
});

afterEach(() => {
	vi.useRealTimers();
});

describe("dragging up to lock", () => {
	it("locks exactly at the threshold and not a pixel before", () => {
		const { thumb, calls } = held();

		thumb.move({ dy: -(LOCK_DRAG_PX - 1) });
		expect(calls).toEqual([]);
		thumb.move({ dy: -LOCK_DRAG_PX });

		expect(calls).toEqual(["lock"]);
	});

	it("shows no progress on the way up", () => {
		const { thumb, gesture, calls } = held();

		thumb.move({ dy: -50 });
		thumb.move({ dx: -80, dy: -50 });

		expect(gesture.dragPx).toBe(0);
		expect(calls).toEqual([]);
	});

	it("locks at once when the finger was already up there", () => {
		const { mic, calls } = setup();
		const thumb = fingerOn(mic);

		thumb.down();
		thumb.move({ dy: -120 });
		vi.advanceTimersByTime(HOLD_MS);

		expect(calls).toEqual(["hold", "lock"]);
	});

	it("counts the distance from the landing point, not from the hold", () => {
		const { mic, calls } = setup();
		const thumb = fingerOn(mic);

		thumb.down();
		thumb.move({ dy: -30 });
		vi.advanceTimersByTime(HOLD_MS);
		thumb.move({ dy: -(LOCK_DRAG_PX - 1) });
		expect(calls).toEqual(["hold"]);
		thumb.move({ dy: -LOCK_DRAG_PX });

		expect(calls).toEqual(["hold", "lock"]);
	});

	it("does not lock when the hold was reset as it started", () => {
		const { mic, calls } = setup({ onHold: (gesture) => gesture.reset() });
		const thumb = fingerOn(mic);

		thumb.down();
		thumb.move({ dy: -120 });
		vi.advanceTimersByTime(HOLD_MS);

		expect(calls).toEqual(["hold"]);
	});

	it("locks when only the lift itself reports the threshold", () => {
		const { thumb, calls, gesture } = held();

		thumb.up({ dy: -LOCK_DRAG_PX });

		expect(calls).toEqual(["lock"]);
		expect(gesture.ignoredPointerId).toBeNull();
	});

	it("sends when lifted before the threshold", () => {
		const { thumb, calls } = held();

		thumb.move({ dy: -(LOCK_DRAG_PX - 1) });
		thumb.up({ dy: -(LOCK_DRAG_PX - 1) });

		expect(calls).toEqual(["release"]);
	});

	it("ignores dragging down and can still lock afterwards", () => {
		const { thumb, calls, gesture } = held();

		thumb.move({ dy: 150 });
		expect(calls).toEqual([]);
		expect(gesture.dragPx).toBe(0);
		thumb.move({ dy: -LOCK_DRAG_PX });

		expect(calls).toEqual(["lock"]);
	});

	it("ignores the finger that locked until it is lifted", () => {
		const { thumb, calls, gesture } = held();

		thumb.move({ dy: -LOCK_DRAG_PX });
		expect(gesture.ignoredPointerId).toBe(1);
		thumb.move({ dx: -CANCEL_DRAG_PX });
		thumb.move({ dy: 300 });
		expect(gesture.dragPx).toBe(0);
		thumb.up();

		expect(gesture.ignoredPointerId).toBeNull();
		expect(calls).toEqual(["lock"]);
	});

	it("keeps ignoring the finger that locked when only its capture is lost", () => {
		const { mic, thumb, gesture } = held();

		thumb.move({ dy: -LOCK_DRAG_PX });
		fire({ type: "lostpointercapture", target: mic });

		expect(gesture.ignoredPointerId).toBe(1);
	});

	it.each(["pointercancel", "lostpointercapture"])(
		"does not discard a locked session on a %s of its finger",
		(type) => {
			const { mic, calls, thumb } = held();

			thumb.move({ dy: -LOCK_DRAG_PX });
			fire({ type, target: mic });

			expect(calls).toEqual(["lock"]);
		},
	);
});

describe.each([
	{ direction: "ltr", sign: -1 },
	{ direction: "rtl", sign: 1 },
] as const)("dragging toward inline start in $direction", (layout) => {
	const { direction, sign } = layout;
	const toward = (px: number) => ({ dx: px * sign });

	it("sets off without a jump once the direction is sure", () => {
		const { thumb, gesture } = held({ direction });

		thumb.move(toward(AXIS_SLOP_PX));
		expect(gesture.dragPx).toBe(0);
		thumb.move(toward(AXIS_SLOP_PX + 1));

		expect(gesture.dragPx).toBe(1);
	});

	it("follows the finger from there", () => {
		const { thumb, gesture } = held({ direction });

		thumb.move(toward(AXIS_SLOP_PX + 45));
		expect(recorderLook(gesture.dragPx)).toEqual({
			drag: 0.25,
			scale: 1.4,
		});
		thumb.move(toward(AXIS_SLOP_PX + 135));
		expect(recorderLook(gesture.dragPx).drag).toBe(0.75);
		thumb.move(toward(AXIS_SLOP_PX + 10));
		expect(gesture.dragPx).toBe(10);
		thumb.move(toward(AXIS_SLOP_PX - 10));

		expect(gesture.dragPx).toBe(0);
	});

	it("is smallest where it cancels", () => {
		const { thumb, seen } = held({ direction });

		thumb.move(toward(CANCEL_DRAG_PX));

		expect(recorderLook(seen.cancel!.dragPx)).toEqual({
			drag: 1,
			scale: 1.1,
		});
	});

	it("cancels exactly at the threshold and not a pixel before", () => {
		const { thumb, calls, gesture } = held({ direction });

		thumb.move(toward(CANCEL_DRAG_PX - 1));
		expect(calls).toEqual([]);
		thumb.move(toward(CANCEL_DRAG_PX));

		expect(calls).toEqual(["cancel"]);
		expect(gesture.dragPx).toBe(0);
		expect(gesture.ignoredPointerId).toBe(1);
	});

	it("sends when lifted before the threshold", () => {
		const { thumb, calls, gesture } = held({ direction });

		thumb.move(toward(CANCEL_DRAG_PX - 1));
		thumb.up(toward(CANCEL_DRAG_PX - 1));

		expect(calls).toEqual(["release"]);
		expect(gesture.dragPx).toBe(0);
	});

	it("does nothing when dragged the other way", () => {
		const { thumb, calls, gesture } = held({ direction });

		thumb.move(toward(-300));

		expect(gesture.dragPx).toBe(0);
		expect(calls).toEqual([]);
	});

	it("never goes past the landing point on the way back", () => {
		const { thumb, gesture } = held({ direction });

		thumb.move(toward(50));
		thumb.move(toward(-50));

		expect(gesture.dragPx).toBe(0);
	});
});

describe("dragging to cancel", () => {
	it("sends nothing after the cancel, whatever that finger does", () => {
		const { thumb, calls } = held();

		thumb.move({ dx: -CANCEL_DRAG_PX });
		thumb.move({ dx: 0, dy: -LOCK_DRAG_PX });
		thumb.up();

		expect(calls).toEqual(["cancel"]);
	});

	it("cancels at once when the finger was already there", () => {
		const { mic, calls } = setup();
		const thumb = fingerOn(mic);

		thumb.down();
		thumb.move({ dx: -250 });
		vi.advanceTimersByTime(HOLD_MS);

		expect(calls).toEqual(["hold", "cancel"]);
	});

	it("cancels when only the lift itself reports the threshold", () => {
		const { thumb, calls } = held();

		thumb.up({ dx: -CANCEL_DRAG_PX });

		expect(calls).toEqual(["cancel"]);
	});

	it.each([
		{ ends: "release", finish: "up", dx: -120, ignored: null },
		{ ends: "cancel", finish: "move", dx: -CANCEL_DRAG_PX, ignored: 1 },
		{ ends: "interrupted", finish: "cancel", dx: -120, ignored: null },
	] as const)(
		"still tells $ends by $finish how far the circle was",
		({ ends, finish, dx, ignored }) => {
			const { thumb, gesture, seen } = held();

			thumb.move({ dx: -120 });
			thumb[finish]({ dx });

			expect(seen[ends]).toEqual({ dragPx: -dx - AXIS_SLOP_PX, ignored });
			expect(gesture.dragPx).toBe(0);
		},
	);

	it("starts the next press from zero", () => {
		const { mic, thumb, gesture } = held();

		thumb.move({ dx: -90 });
		thumb.up({ dx: -90 });
		fingerOn(mic).down();
		vi.advanceTimersByTime(HOLD_MS);

		expect(gesture.dragPx).toBe(0);
	});

	it("updates whoever renders the drag", () => {
		const { thumb, gesture } = held();
		const rendered: number[] = [];
		const stop = $effect.root(() => {
			$effect(() => {
				rendered.push(gesture.dragPx);
			});
		});

		flushSync();
		thumb.move({ dx: -100 });
		flushSync();
		stop();

		expect(rendered).toEqual([0, 100 - AXIS_SLOP_PX]);
	});
});

describe.each(["pen", "touch", "mouse"])("a %s off the mic", (pointerType) => {
	const elsewhere = () => fingerOn(document.body, { pointerType });

	it("is followed while nothing captures it", () => {
		const { gesture } = held({}, { pointerType });

		elsewhere().move({ dx: -140 });

		expect(gesture.dragPx).toBe(140 - AXIS_SLOP_PX);
	});

	it("locks on the way, not on the lift", () => {
		const { calls, gesture } = held({}, { pointerType });

		elsewhere().move({ dy: -LOCK_DRAG_PX });
		expect(calls).toEqual(["lock"]);
		expect(gesture.ignoredPointerId).toBe(1);
		elsewhere().up({ dy: -LOCK_DRAG_PX });

		expect(calls).toEqual(["lock"]);
		expect(gesture.ignoredPointerId).toBeNull();
	});

	it("cancels on the way, not on the lift", () => {
		const { calls } = held({}, { pointerType });

		elsewhere().move({ dx: -CANCEL_DRAG_PX });

		expect(calls).toEqual(["cancel"]);
	});
});

describe("choosing the axis", () => {
	it("stays undecided until a distance exceeds the slop", () => {
		const { thumb, calls, gesture } = held();

		thumb.move({ dx: -AXIS_SLOP_PX, dy: -AXIS_SLOP_PX });
		expect(gesture.dragPx).toBe(0);
		thumb.move({ dx: -(AXIS_SLOP_PX + 1), dy: -AXIS_SLOP_PX });
		expect(gesture.dragPx).toBe(1);
		thumb.move({ dx: -(AXIS_SLOP_PX + 1), dy: -LOCK_DRAG_PX });

		expect(calls).toEqual([]);
	});

	it("keeps going up once up came first", () => {
		const { thumb, calls, gesture } = held();

		thumb.move({ dy: -30 });
		thumb.move({ dx: -CANCEL_DRAG_PX, dy: -30 });
		expect(gesture.dragPx).toBe(0);
		expect(calls).toEqual([]);
		thumb.move({ dx: -CANCEL_DRAG_PX, dy: -LOCK_DRAG_PX });

		expect(calls).toEqual(["lock"]);
	});

	it("keeps going sideways once sideways came first", () => {
		const { thumb, calls, gesture } = held();

		thumb.move({ dx: -30 });
		thumb.move({ dx: -30, dy: -LOCK_DRAG_PX });
		expect(calls).toEqual([]);
		expect(gesture.dragPx).toBe(30 - AXIS_SLOP_PX);
		thumb.move({ dx: -CANCEL_DRAG_PX, dy: -LOCK_DRAG_PX });

		expect(calls).toEqual(["cancel"]);
	});

	it("goes up on a perfect diagonal", () => {
		const { thumb, calls, gesture } = held();

		thumb.move({ dx: -50, dy: -50 });
		expect(gesture.dragPx).toBe(0);
		thumb.move({ dx: -CANCEL_DRAG_PX, dy: -50 });

		expect(calls).toEqual([]);
	});

	it("goes to the larger distance when both exceed the slop at once", () => {
		const { thumb, gesture } = held();

		thumb.move({ dx: -51, dy: -50 });

		expect(gesture.dragPx).toBe(51 - AXIS_SLOP_PX);
	});

	it.each([
		{ sign: -1, direction: "ltr" },
		{ sign: 1, direction: "rtl" },
	] as const)(
		"lets a roll that is mostly down decide nothing in $direction",
		({ sign, direction }) => {
			const { thumb, calls, gesture } = held({ direction });

			thumb.move({ dx: AXIS_SLOP_PX * sign, dy: 40 });
			expect(gesture.dragPx).toBe(0);
			thumb.move({ dx: AXIS_SLOP_PX * sign, dy: -LOCK_DRAG_PX });

			expect(calls).toEqual(["lock"]);
		},
	);

	it.each([
		{ sign: -1, direction: "ltr" },
		{ sign: 1, direction: "rtl" },
	] as const)(
		"lets a roll that is mostly outward decide nothing in $direction",
		({ sign, direction }) => {
			const { thumb, calls, gesture } = held({ direction });

			const dy = -(AXIS_SLOP_PX + 1);
			thumb.move({ dx: -40 * sign, dy });
			thumb.move({ dx: 120 * sign, dy });
			expect(gesture.dragPx).toBe(120 - AXIS_SLOP_PX);
			thumb.move({ dx: CANCEL_DRAG_PX * sign, dy });

			expect(calls).toEqual(["cancel"]);
		},
	);

	it("sets off without a jump however far down the finger went", () => {
		const { thumb, gesture } = held();

		thumb.move({ dx: -AXIS_SLOP_PX, dy: 80 });
		expect(gesture.dragPx).toBe(0);
		thumb.move({ dx: -(AXIS_SLOP_PX + 1), dy: 80 });

		expect(gesture.dragPx).toBe(1);
	});

	it("tells how close the finger is to locking", () => {
		const { thumb, gesture } = held();
		const progress: number[] = [];

		for (const up of [
			AXIS_SLOP_PX,
			AXIS_SLOP_PX + 8,
			LOCK_DRAG_PX - 20,
			AXIS_SLOP_PX - 10,
			-40,
		]) {
			thumb.move({ dy: -up });
			progress.push(gesture.lockProgress);
		}

		expect(progress).toEqual([0, 0.2, 0.5, 0, 0]);
		expect(gesture.sliding).toBe(false);
	});

	it.each(["up", "cancel"] as const)(
		"tells how far the finger rose until it is gone by %s",
		(end) => {
			const { thumb, gesture } = held();

			thumb.move({ dy: -7 });
			expect(gesture.risePx).toBe(7);
			thumb.move({ dy: -50 });
			expect(gesture.risePx).toBe(50);
			thumb[end]({ dy: -50 });

			expect(gesture.risePx).toBe(0);
		},
	);

	it("keeps the lock closed once it locked, until the next press", () => {
		const { mic, thumb, gesture } = held();

		thumb.move({ dy: -LOCK_DRAG_PX - 50 });
		expect(gesture.lockProgress).toBe(1);
		thumb.up();
		fingerOn(mic).down();

		expect(gesture.lockProgress).toBe(0);
	});

	it("says that it slides until the finger is back or lifts", () => {
		const { mic, thumb, gesture } = held();
		const sliding = (dx: number) => {
			thumb.move({ dx });
			return gesture.sliding;
		};

		expect(sliding(-AXIS_SLOP_PX)).toBe(false);
		expect(sliding(-(AXIS_SLOP_PX + 1))).toBe(true);
		expect(sliding(-(AXIS_RETURN_PX + 1))).toBe(true);
		expect(sliding(-AXIS_RETURN_PX)).toBe(false);
		expect(sliding(-(AXIS_RETURN_PX + AXIS_SLOP_PX))).toBe(false);
		expect(sliding(-(AXIS_RETURN_PX + AXIS_SLOP_PX + 1))).toBe(true);
		thumb.up({ dx: -(AXIS_RETURN_PX + AXIS_SLOP_PX + 1) });
		fingerOn(mic).down();

		expect(gesture.sliding).toBe(false);
	});

	it("decides afresh for the next press", () => {
		const { mic, calls, thumb } = held();

		thumb.move({ dx: -30 });
		thumb.up({ dx: -30 });
		const next = fingerOn(mic);
		next.down();
		vi.advanceTimersByTime(HOLD_MS);
		next.move({ dy: -LOCK_DRAG_PX });

		expect(calls).toEqual(["release", "hold", "lock"]);
	});
});

describe("changing one's mind", () => {
	it("cancels after going up, back down and then sideways", () => {
		const { thumb, calls, gesture } = held();

		for (const dy of [-30, -50, -30, -10]) thumb.move({ dy });
		thumb.move({ dx: -AXIS_SLOP_PX, dy: -10 });
		expect(gesture.dragPx).toBe(0);
		thumb.move({ dx: -(AXIS_SLOP_PX + 1), dy: -10 });
		expect(gesture.dragPx).toBe(1);
		expect(gesture.sliding).toBe(true);
		thumb.move({ dx: -CANCEL_DRAG_PX, dy: -10 });

		expect(calls).toEqual(["cancel"]);
	});

	it("locks after sliding and coming back", () => {
		const { thumb, calls, gesture } = held();

		thumb.move({ dx: -120 });
		thumb.move({ dx: 0 });
		expect(gesture.dragPx).toBe(0);
		expect(gesture.sliding).toBe(false);
		thumb.move({ dy: -LOCK_DRAG_PX });

		expect(calls).toEqual(["lock"]);
	});

	it.each([
		[
			[
				{ dx: -30, dy: -50 },
				{ dx: -30, dy: -10 },
			],
		],
		[[{ dx: -60 }, { dx: -60, dy: -90 }, { dx: -5, dy: -90 }]],
	])(
		"releases a swipe the page was too busy to see, wherever it turned",
		(moves) => {
			const { mic, calls } = setup();
			const thumb = fingerOn(mic, { timeStamp: Date.now() });

			thumb.down();
			vi.advanceTimersByTime(HOLD_MS);
			for (const move of moves) thumb.move(move);
			thumb.up(moves.at(-1));

			expect(calls).toEqual(["hold", "release"]);
		},
	);
});

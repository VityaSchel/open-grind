// @vitest-environment jsdom

import {
	afterEach,
	beforeEach,
	describe,
	expect,
	it,
	onTestFinished,
	vi,
} from "vitest";

import { touchHeld } from "#lib/platform/held-touch.ts";
import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import { CLICK_ECHO_MS, TAP_SLOP_PX } from "./press";
import {
	AXIS_RETURN_PX,
	AXIS_SLOP_PX,
	CANCEL_DRAG_PX,
	LOCK_DRAG_PX,
} from "./voice-drag";
import {
	click,
	fingerOn,
	fire,
	held,
	setup,
} from "./voice-gesture-test-helpers";
import { HOLD_MS } from "./voice-gesture.svelte";

beforeEach(() => {
	vi.useFakeTimers();
});

afterEach(() => {
	vi.useRealTimers();
});

describe("thresholds", () => {
	it("keeps the owner's distances and the hold delay", () => {
		expect({
			HOLD_MS,
			LOCK_DRAG_PX,
			CANCEL_DRAG_PX,
			AXIS_SLOP_PX,
			AXIS_RETURN_PX,
			TAP_SLOP_PX,
		}).toEqual({
			HOLD_MS: 200,
			LOCK_DRAG_PX: 60,
			CANCEL_DRAG_PX: 200,
			AXIS_SLOP_PX: 20,
			AXIS_RETURN_PX: 10,
			TAP_SLOP_PX: 12,
		});
	});
});

describe("tapping the mic", () => {
	it("taps when the finger lifts before the hold delay", () => {
		const { mic, calls } = setup();
		const thumb = fingerOn(mic);

		thumb.down();
		vi.advanceTimersByTime(HOLD_MS - 1);
		thumb.up();
		vi.runAllTimers();

		expect(calls).toEqual(["tap"]);
	});

	it.each([
		{ dx: TAP_SLOP_PX, dy: 0, calls: ["tap"] },
		{ dx: 0, dy: -TAP_SLOP_PX, calls: ["tap"] },
		{ dx: TAP_SLOP_PX + 1, dy: 0, calls: [] },
		{ dx: -TAP_SLOP_PX, dy: -TAP_SLOP_PX, calls: [] },
	])(
		"judges a quick lift at $dx,$dy from the landing point as $calls",
		({ dx, dy, calls: expected }) => {
			const { mic, calls } = setup();
			const thumb = fingerOn(mic);

			thumb.down();
			thumb.move({ dx, dy });
			thumb.up({ dx, dy });
			vi.runAllTimers();

			expect(calls).toEqual(expected);
		},
	);

	it("taps when the finger wandered off and came back", () => {
		const { mic, calls } = setup();
		const thumb = fingerOn(mic);

		thumb.down();
		thumb.move({ dy: -60 });
		thumb.up({ dy: -5 });

		expect(calls).toEqual(["tap"]);
	});

	it("does nothing while disabled", () => {
		const { mic, calls, state } = setup();
		state.enabled = false;
		const thumb = fingerOn(mic);

		thumb.down();
		thumb.up();
		thumb.down();
		vi.advanceTimersByTime(HOLD_MS);
		thumb.up();
		click(mic, { detail: 0 });

		expect(calls).toEqual([]);
	});

	it("does nothing for a press that began while disabled", () => {
		const { mic, calls, state } = setup();
		state.enabled = false;
		const thumb = fingerOn(mic);

		thumb.down();
		state.enabled = true;
		thumb.up();
		state.enabled = false;
		thumb.down();
		state.enabled = true;
		vi.advanceTimersByTime(HOLD_MS);

		expect(calls).toEqual([]);
	});

	it("does nothing for a keyboard click while disabled", () => {
		const { mic, calls, state } = setup();
		state.enabled = false;

		click(mic, { detail: 0 });

		expect(calls).toEqual([]);
	});

	it("does nothing when it became disabled before the lift", () => {
		const { mic, calls, state } = setup();
		const thumb = fingerOn(mic);

		thumb.down();
		state.enabled = false;
		thumb.up();

		expect(calls).toEqual([]);
	});

	it.each(["pointercancel", "lostpointercapture"])(
		"drops the press on a %s before the hold delay",
		(type) => {
			const { mic, calls } = setup();

			fingerOn(mic).down();
			fire({ type, target: mic });
			vi.advanceTimersByTime(HOLD_MS);
			fingerOn(mic).up();

			expect(calls).toEqual([]);
		},
	);
});

describe("clicks", () => {
	it("starts from the keyboard or assistive tech without any pointer", () => {
		const { mic, calls } = setup();

		click(mic, { detail: 0 });

		expect(calls).toEqual(["tap"]);
	});

	it("starts from an assistive click that reports no pointer type", () => {
		const { mic, calls } = setup();

		click(mic, { detail: 1, pointerType: "" });

		expect(calls).toEqual(["tap"]);
	});

	it.each([0, 1])(
		"ignores the trailing click with detail %i of the same tap",
		(detail) => {
			const { mic, calls } = setup();
			const thumb = fingerOn(mic);

			thumb.down();
			thumb.up();
			click(mic, { detail });

			expect(calls).toEqual(["tap"]);
		},
	);

	it.each([0, 1])(
		"does not turn the click with detail %i after a mouse hold into a tap",
		(detail) => {
			const { mic, calls } = setup();
			const mouse = fingerOn(mic, { pointerType: "mouse" });

			mouse.down();
			vi.advanceTimersByTime(HOLD_MS + 3_000);
			mouse.up();
			click(mic, { detail });

			expect(calls).toEqual(["hold", "release"]);
		},
	);

	it("does not turn the click after a locked mouse hold into a tap", () => {
		const { mic, calls, thumb: mouse } = held({}, { pointerType: "mouse" });

		mouse.move({ dy: -LOCK_DRAG_PX });
		vi.advanceTimersByTime(CLICK_ECHO_MS * 2);
		mouse.up({ dy: -LOCK_DRAG_PX });
		click(mic, { detail: 0 });

		expect(calls).toEqual(["lock"]);
	});

	it("ignores a pointer click whose press began on another element", () => {
		const { mic, calls } = setup();

		click(mic, { detail: 1 });

		expect(calls).toEqual([]);
	});

	it("accepts the keyboard again once the trailing click cannot come", () => {
		const { mic, calls } = setup();
		const thumb = fingerOn(mic);

		thumb.down();
		thumb.up();
		vi.advanceTimersByTime(CLICK_ECHO_MS);
		click(mic, { detail: 0 });

		expect(calls).toEqual(["tap", "tap"]);
	});

	it("ignores the keyboard while a finger is on the mic", () => {
		const { mic, calls } = held();

		click(mic, { detail: 0 });

		expect(calls).toEqual([]);
	});

	it("accepts the keyboard right after a touch that was taken away", () => {
		const { mic, calls } = setup();
		const thumb = fingerOn(mic);

		thumb.down();
		thumb.cancel();
		click(mic, { detail: 0 });

		expect(calls).toEqual(["tap"]);
	});
});

describe("holding the mic", () => {
	it("starts holding exactly at the hold delay", () => {
		const { mic, calls } = setup();

		fingerOn(mic).down();
		vi.advanceTimersByTime(HOLD_MS - 1);
		expect(calls).toEqual([]);
		vi.advanceTimersByTime(1);

		expect(calls).toEqual(["hold"]);
	});

	it("releases when the finger lifts", () => {
		const { thumb, calls } = held();

		thumb.up();

		expect(calls).toEqual(["release"]);
	});

	it("keeps the hold through moves before the delay", () => {
		const { mic, calls } = setup();
		const thumb = fingerOn(mic);

		thumb.down();
		thumb.move({ dx: 40, dy: 40 });
		vi.advanceTimersByTime(HOLD_MS);

		expect(calls).toEqual(["hold"]);
	});

	it("does not hold when it became disabled meanwhile", () => {
		const { mic, calls, state, gesture } = setup();
		const thumb = fingerOn(mic);

		thumb.down();
		state.enabled = false;
		vi.advanceTimersByTime(HOLD_MS);
		expect(gesture.ignoredPointerId).toBe(1);
		thumb.move({ dy: -LOCK_DRAG_PX });
		thumb.up();

		expect(calls).toEqual([]);
	});

	it.each(["pointercancel", "lostpointercapture"])(
		"is interrupted, neither released nor canceled, by a %s",
		(type) => {
			const { mic, calls, thumb } = held();

			fire({ type, target: mic });
			thumb.up();

			expect(calls).toEqual(["interrupted"]);
		},
	);

	it("ignores a right mouse button", () => {
		const { mic, calls } = setup();
		const mouse = fingerOn(mic, { pointerType: "mouse", button: 2 });

		mouse.down();
		vi.advanceTimersByTime(HOLD_MS);
		mouse.up();

		expect(calls).toEqual([]);
	});

	it.each([
		{ platform: "macos", calls: [] },
		{ platform: "linux", calls: ["hold", "release"] },
		{ platform: "windows", calls: ["hold", "release"] },
	] as const)(
		"takes a Control-click on $platform for a secondary click only on a Mac",
		({ platform, calls: expected }) => {
			runningOn(platform);
			onTestFinished(resetPlatform);
			const { mic, calls } = setup();
			const mouse = fingerOn(mic, {
				pointerType: "mouse",
				ctrlKey: true,
			});

			mouse.down();
			vi.advanceTimersByTime(HOLD_MS);
			mouse.up({});
			click(mic, { detail: 1, pointerType: "mouse" });

			expect(calls).toEqual(expected);
		},
	);

	it("captures a mouse but never a touch", () => {
		const { mic, capture } = setup();

		fingerOn(mic).down();
		fingerOn(mic).up();
		expect(capture).not.toHaveBeenCalled();
		fingerOn(mic, { pointerType: "mouse", pointerId: 7 }).down();

		expect(capture).toHaveBeenCalledExactlyOnceWith(7);
	});

	it("releases when the lift lands outside the mic", () => {
		const { calls } = held();

		fingerOn(document.body).up();

		expect(calls).toEqual(["release"]);
	});

	it("is interrupted when the lift was missed and a new touch begins", () => {
		const { calls } = held();

		fingerOn(document.body, { pointerId: 2, isPrimary: true }).down();

		expect(calls).toEqual(["interrupted"]);
	});

	it("keeps the hold locked when the page was too busy to see it was a tap", () => {
		const { mic, calls } = setup();
		const landed = Date.now();

		fingerOn(mic).down();
		vi.advanceTimersByTime(HOLD_MS + 600);
		expect(calls).toEqual(["hold"]);
		fingerOn(mic, { timeStamp: landed + HOLD_MS - 1 }).up();

		expect(calls).toEqual(["hold", "lock"]);
	});

	it("releases a swipe the page was too busy to see", () => {
		const { mic, calls } = setup();
		const landed = Date.now();

		fingerOn(mic).down();
		vi.advanceTimersByTime(HOLD_MS + 600);
		fingerOn(mic, { timeStamp: landed + HOLD_MS - 1 }).up({
			dx: TAP_SLOP_PX + 1,
		});

		expect(calls).toEqual(["hold", "release"]);
	});

	it("releases when the finger was down for exactly the hold delay", () => {
		const { mic, calls } = setup();
		const landed = Date.now();

		fingerOn(mic).down();
		vi.advanceTimersByTime(HOLD_MS + 600);
		fingerOn(mic, { timeStamp: landed + HOLD_MS }).up();

		expect(calls).toEqual(["hold", "release"]);
	});

	it("starts nothing for a hold that was over before the page saw it", () => {
		const { mic, calls } = setup();
		const landed = Date.now();

		fingerOn(mic).down();
		fingerOn(mic, { timeStamp: landed + HOLD_MS }).up();
		vi.runAllTimers();

		expect(calls).toEqual([]);
	});

	it("holds the touch against the back swipe only while it counts", () => {
		const { mic } = setup();
		const thumb = fingerOn(mic);

		thumb.down();
		expect(touchHeld()).toBe(true);
		vi.advanceTimersByTime(HOLD_MS);
		thumb.move({ dy: -LOCK_DRAG_PX });
		expect(touchHeld()).toBe(false);
		thumb.up();
		thumb.down();
		expect(touchHeld()).toBe(true);
		thumb.up();

		expect(touchHeld()).toBe(false);
	});
});

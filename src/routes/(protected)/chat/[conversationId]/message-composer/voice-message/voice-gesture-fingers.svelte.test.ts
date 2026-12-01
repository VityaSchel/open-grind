// @vitest-environment jsdom

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { touchHeld } from "#lib/platform/held-touch.ts";
import { CANCEL_DRAG_PX, LOCK_DRAG_PX } from "./voice-drag";
import { fingerOn, fire, held, setup } from "./voice-gesture-test-helpers";
import { HOLD_MS, LIFT_PATIENCE_MS } from "./voice-gesture.svelte";

beforeEach(() => {
	vi.useFakeTimers();
});

afterEach(() => {
	vi.useRealTimers();
});

describe("several fingers", () => {
	it("ignores a second finger on the mic while one is active", () => {
		const { mic, calls, gesture } = held();
		const second = fingerOn(mic, { pointerId: 2 });

		second.down();
		second.move({ dx: -CANCEL_DRAG_PX, dy: -LOCK_DRAG_PX });
		second.up();
		second.down();
		second.cancel();
		vi.advanceTimersByTime(HOLD_MS);

		expect(calls).toEqual([]);
		expect(gesture.dragPx).toBe(0);
	});

	it("still follows the first finger after the second one came and went", () => {
		const { mic, calls, thumb } = held();
		const second = fingerOn(mic, { pointerId: 2 });

		second.down();
		second.up();
		thumb.move({ dy: -LOCK_DRAG_PX });

		expect(calls).toEqual(["lock"]);
	});

	it("lets another finger start while the one that canceled is still down", () => {
		const { mic, calls, thumb } = held();
		const second = fingerOn(mic, { pointerId: 2 });

		thumb.move({ dx: -CANCEL_DRAG_PX });
		second.down();
		second.up();

		expect(calls).toEqual(["cancel", "tap"]);
	});

	it("keeps ignoring the one that canceled while another finger holds", () => {
		const { mic, calls, thumb, gesture } = held();
		const second = fingerOn(mic, { pointerId: 2 });

		thumb.move({ dx: -CANCEL_DRAG_PX });
		second.down();
		vi.advanceTimersByTime(HOLD_MS);
		calls.length = 0;
		thumb.move({ dy: -LOCK_DRAG_PX });
		thumb.up();
		expect(calls).toEqual([]);
		expect(gesture.ignoredPointerId).toBeNull();
		second.up();

		expect(calls).toEqual(["release"]);
	});

	it("does not mistake a second finger elsewhere for a missed lift", () => {
		const { calls } = held();

		fingerOn(document.body, { pointerId: 2 }).down();

		expect(calls).toEqual([]);
	});

	it("still hears a lift outside the mic after a second finger lifted", () => {
		const { calls } = held();

		fingerOn(document.body, { pointerId: 2 }).up();
		fingerOn(document.body).up();

		expect(calls).toEqual(["release"]);
	});

	describe("a mouse that moves without its button", () => {
		const released = () =>
			fingerOn(window, { pointerType: "mouse", buttons: 0 });

		it("is waited for before its hold is interrupted", () => {
			const { calls } = held({}, { pointerType: "mouse" });

			released().move();
			vi.advanceTimersByTime(LIFT_PATIENCE_MS - 1);
			expect(calls).toEqual([]);
			vi.advanceTimersByTime(1);

			expect(calls).toEqual(["interrupted"]);
		});

		it("is interrupted once, however much it moves meanwhile", () => {
			const { calls, gesture } = held({}, { pointerType: "mouse" });

			for (let moves = 0; moves < 5; moves++) {
				released().move({ dx: -120 });
				vi.advanceTimersByTime(LIFT_PATIENCE_MS / 5);
			}

			expect(calls).toEqual(["interrupted"]);
			expect(gesture.dragPx).toBe(0);
		});

		it("sends when its release arrives late", () => {
			const { calls } = held({}, { pointerType: "mouse" });

			released().move();
			vi.advanceTimersByTime(LIFT_PATIENCE_MS - 1);
			released().up();
			vi.advanceTimersByTime(LIFT_PATIENCE_MS);

			expect(calls).toEqual(["release"]);
		});

		it("still taps when the release of a tap arrives late", () => {
			const { mic, calls } = setup();
			fingerOn(mic, { pointerType: "mouse" }).down();

			released().move();
			vi.advanceTimersByTime(20);
			released().up();

			expect(calls).toEqual(["tap"]);
		});

		it("is forgotten when the recording was locked", () => {
			const { gesture, thumb } = held({}, { pointerType: "mouse" });
			thumb.move({ dy: -LOCK_DRAG_PX });
			expect(gesture.ignoredPointerId).toBe(1);

			released().move();
			vi.advanceTimersByTime(LIFT_PATIENCE_MS);

			expect(gesture.ignoredPointerId).toBeNull();
		});

		it("leaves the next press alone", () => {
			const { mic, calls } = held({}, { pointerType: "mouse" });
			released().move();

			const again = fingerOn(mic, { pointerType: "mouse" });
			again.down();
			expect(calls).toEqual(["interrupted"]);
			vi.advanceTimersByTime(LIFT_PATIENCE_MS);

			expect(calls).toEqual(["interrupted", "hold"]);
			again.up();
			expect(calls).toEqual(["interrupted", "hold", "release"]);
		});

		it("leaves the next press alone after several moves and a late release", () => {
			const { mic, calls } = held({}, { pointerType: "mouse" });
			for (let moves = 0; moves < 3; moves++) {
				released().move();
				vi.advanceTimersByTime(20);
			}
			released().up();

			fingerOn(mic, { pointerType: "mouse" }).down();
			vi.advanceTimersByTime(2 * LIFT_PATIENCE_MS);

			expect(calls).toEqual(["release", "hold"]);
		});

		it("is noticed every time", () => {
			const { mic, calls } = held({}, { pointerType: "mouse" });
			released().move();
			vi.advanceTimersByTime(LIFT_PATIENCE_MS);

			fingerOn(mic, { pointerType: "mouse" }).down();
			vi.advanceTimersByTime(HOLD_MS);
			released().move();
			vi.advanceTimersByTime(LIFT_PATIENCE_MS);

			expect(calls).toEqual(["interrupted", "hold", "interrupted"]);
		});

		it("is not waited for after the gesture is gone", () => {
			const { gesture, calls } = held({}, { pointerType: "mouse" });
			released().move();

			gesture.destroy();

			expect(vi.getTimerCount()).toBe(0);
			expect(calls).toEqual([]);
		});

		it("is taken for a release when the move itself is one", () => {
			const { calls } = held({}, { pointerType: "mouse" });

			fingerOn(window, {
				pointerType: "mouse",
				button: 0,
				buttons: 2,
			}).move();
			expect(calls).toEqual(["release"]);

			fingerOn(window, { pointerType: "mouse", button: 2 }).up();
			expect(calls).toEqual(["release"]);
		});
	});

	it.each(["touch", "pen"])(
		"follows a %s that reports no buttons",
		(pointerType) => {
			const { gesture, calls } = held({}, { pointerType });

			fingerOn(window, { pointerType, buttons: 0 }).move({ dx: -60 });

			expect(calls).toEqual([]);
			expect(gesture.dragPx).toBeGreaterThan(0);
		},
	);

	it("follows a mouse that is still pressed", () => {
		const { gesture, calls } = held({}, { pointerType: "mouse" });

		fingerOn(window, { pointerType: "mouse", buttons: 3 }).move({
			dx: -60,
		});

		expect(calls).toEqual([]);
		expect(gesture.dragPx).toBeGreaterThan(0);
	});

	it("does not mistake the mouse for a missed lift of the finger", () => {
		const { calls } = held();

		fingerOn(document.body, {
			pointerId: 9,
			pointerType: "mouse",
			isPrimary: true,
		}).down();

		expect(calls).toEqual([]);
	});
});

describe("reset", () => {
	it("drops the hold without reporting anything and returns the drag", () => {
		const { thumb, calls, gesture } = held();

		thumb.move({ dx: -120 });
		gesture.reset();
		expect(gesture.dragPx).toBe(0);
		thumb.move({ dx: -CANCEL_DRAG_PX });
		thumb.up();

		expect(calls).toEqual([]);
		expect(gesture.dragPx).toBe(0);
	});

	it("drops a press that has not become a hold", () => {
		const { mic, calls, gesture } = setup();
		const thumb = fingerOn(mic);

		thumb.down();
		gesture.reset();
		vi.advanceTimersByTime(HOLD_MS);
		thumb.up();

		expect(calls).toEqual([]);
	});

	it.each(["pointerup", "pointercancel"])(
		"ignores the finger until its %s reaches the window",
		(type) => {
			const { gesture, calls } = held();

			gesture.reset();
			expect(gesture.ignoredPointerId).toBe(1);
			fire({ type, target: window, pointerId: 2 });
			expect(gesture.ignoredPointerId).toBe(1);
			fire({ type, target: window });

			expect(gesture.ignoredPointerId).toBeNull();
			expect(calls).toEqual([]);
		},
	);

	it("hears the lift even when somebody stops the event", () => {
		const { gesture } = held();
		const stop = (event: Event) => event.stopPropagation();
		document.addEventListener("pointerup", stop, true);

		gesture.reset();
		fingerOn(document.body).up();
		document.removeEventListener("pointerup", stop, true);

		expect(gesture.ignoredPointerId).toBeNull();
	});

	it("recovers from a missed lift when the next touch begins", () => {
		const { mic, gesture, calls } = held();

		gesture.reset();
		const next = fingerOn(mic, { pointerId: 5, isPrimary: true });
		next.down();
		expect(gesture.ignoredPointerId).toBeNull();
		next.up();

		expect(calls).toEqual(["tap"]);
	});

	it("keeps ignoring the finger when the mouse is pressed", () => {
		const { gesture } = held();

		gesture.reset();
		fingerOn(document.body, {
			pointerId: 9,
			pointerType: "mouse",
			isPrimary: true,
		}).down();

		expect(gesture.ignoredPointerId).toBe(1);
	});

	it("keeps ignoring nobody when no finger is down", () => {
		const { gesture } = setup();

		gesture.reset();

		expect(gesture.ignoredPointerId).toBeNull();
	});

	it("tells whoever renders that a finger is being ignored", () => {
		const { thumb, gesture } = held();
		const rendered: (number | null)[] = [];
		const stop = $effect.root(() => {
			$effect(() => {
				rendered.push(gesture.ignoredPointerId);
			});
		});

		flushSync();
		thumb.move({ dy: -LOCK_DRAG_PX });
		flushSync();
		thumb.up();
		flushSync();
		stop();

		expect(rendered).toEqual([null, 1, null]);
	});
});

describe("destroy", () => {
	it("forgets everything and reports nothing", () => {
		const { thumb, gesture, calls } = held();

		thumb.move({ dx: -120 });
		gesture.destroy();
		fingerOn(document.body).up();

		expect(calls).toEqual([]);
		expect(gesture.dragPx).toBe(0);
		expect(gesture.ignoredPointerId).toBeNull();
		expect(touchHeld()).toBe(false);
		expect(vi.getTimerCount()).toBe(0);
	});

	it("leaves no timer behind after a tap", () => {
		const { mic, gesture } = setup();
		const thumb = fingerOn(mic);

		thumb.down();
		thumb.up();
		gesture.destroy();

		expect(vi.getTimerCount()).toBe(0);
	});

	it("cancels a hold that has not started", () => {
		const { mic, gesture, calls } = setup();

		fingerOn(mic).down();
		gesture.destroy();
		vi.advanceTimersByTime(HOLD_MS);

		expect(calls).toEqual([]);
	});

	it.each(["active", "ignored"])(
		"stops listening on the window when a finger is %s",
		(finger) => {
			const added = vi.spyOn(window, "addEventListener");
			const { gesture } = held();
			if (finger === "ignored") gesture.reset();
			const signals = added.mock.calls.map(
				([, , options]) =>
					(options as AddEventListenerOptions | undefined)?.signal,
			);

			gesture.destroy();

			expect(signals).toHaveLength(4);
			expect(signals.every((signal) => signal?.aborted)).toBe(true);
			added.mockRestore();
		},
	);

	it("does not leave window listeners behind after a lift", () => {
		const added = vi.spyOn(window, "addEventListener");
		const { thumb } = held();
		const signal = (
			added.mock.calls[0]?.[2] as AddEventListenerOptions | undefined
		)?.signal;

		expect(signal?.aborted).toBe(false);
		thumb.up();

		expect(signal?.aborted).toBe(true);
		added.mockRestore();
	});
});

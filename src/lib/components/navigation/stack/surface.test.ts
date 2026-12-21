import { describe, expect, it, vi } from "vitest";

import { type StackMotion, stackMotion } from "./motion";
import { frontClearedAtRest, paneSurface } from "./surface";

const slide = stackMotion({ platform: "android" });
const windows = stackMotion({ platform: "windows" });

function paneAt(easedProgress: number | null) {
	const pane = document.createElement("div");
	const timing = { progress: easedProgress };
	let finish!: () => void;
	const animation = {
		finished: new Promise<void>((resolve) => {
			finish = resolve;
		}),
		cancel: vi.fn(),
		effect: { target: pane, getComputedTiming: () => timing } as {
			target: Element | null;
			getComputedTiming: () => object;
		} | null,
	};
	const animate = vi.fn(() => animation as unknown as Animation);
	pane.animate = animate;
	return { pane, animate, animation, timing, finish: () => finish() };
}

function surfaceOver({
	front,
	back,
	motion = slide,
}: {
	front: HTMLElement;
	back: HTMLElement;
	motion?: StackMotion;
}) {
	return paneSurface({
		panes: () => ({ front, back, dim: null }),
		parallax: () => true,
		motion,
	});
}

describe("paneSurface", () => {
	it("stops a running settle where its eased progress had reached", () => {
		const front = paneAt(0.25);
		const back = paneAt(0.25);
		const running = surfaceOver({
			front: front.pane,
			back: back.pane,
		}).animate({ from: 1, to: 0, duration: 540, easing: "linear" });

		expect(running.cancel()).toBe(0.75);
		expect(front.animation.cancel).toHaveBeenCalledOnce();
		expect(back.animation.cancel).toHaveBeenCalledOnce();
	});

	it("reports the target when the settle has no progress to read", () => {
		const running = surfaceOver({
			front: paneAt(null).pane,
			back: paneAt(null).pane,
		}).animate({ from: 0, to: 1, duration: 540, easing: "linear" });

		expect(running.cancel()).toBe(1);
	});

	it("hands over a running settle's clock without letting it move the panes", () => {
		const front = paneAt(0.25);
		const back = paneAt(0.25);
		const running = surfaceOver({
			front: front.pane,
			back: back.pane,
		}).animate({ from: 1, to: 0, duration: 540, easing: "linear" });

		const reached = running.detach();

		expect(front.animation.effect?.target).toBeNull();
		expect(front.animation.cancel).not.toHaveBeenCalled();
		expect(back.animation.cancel).toHaveBeenCalledOnce();
		expect(reached()).toBe(0.75);
		front.timing.progress = 0.5;
		expect(reached()).toBe(0.5);
		front.timing.progress = null;
		expect(reached()).toBe(0);
	});

	it("lets a handed-over clock run out without reporting a finished settle or moving the panes", async () => {
		const front = paneAt(0.25);
		const back = paneAt(0.25);
		const running = surfaceOver({
			front: front.pane,
			back: back.pane,
		}).animate({ from: 1, to: 0, duration: 540, easing: "linear" });
		running.detach();

		front.finish();
		back.finish();

		expect(await running.completed).toBe(false);
		expect(front.pane.style.transform).toBe("");
		expect(back.pane.style.transform).toBe("");
	});

	it("lets go of both panes once a settle finishes or stops, since WebKit keeps the animation", async () => {
		const front = paneAt(0.25);
		const back = paneAt(0.25);
		const surface = surfaceOver({ front: front.pane, back: back.pane });
		const settle = { from: 1, to: 0, duration: 540, easing: "linear" };

		const finished = surface.animate(settle);
		front.finish();
		back.finish();
		await finished.completed;
		expect(front.animation.effect).toBeNull();
		expect(back.animation.effect).toBeNull();

		const stopped = { front: paneAt(0.25), back: paneAt(0.25) };
		surfaceOver({ front: stopped.front.pane, back: stopped.back.pane })
			.animate(settle)
			.cancel();
		expect(stopped.front.animation.effect).toBeNull();
		expect(stopped.back.animation.effect).toBeNull();
	});

	it("applies an instant settle right away and reports its target", async () => {
		const front = document.createElement("div");
		const running = surfaceOver({
			front,
			back: document.createElement("div"),
		}).animate({ from: 1, to: 0, duration: 0, easing: "linear" });

		expect(front.style.transform).toBe("translate3d(0.000%,0,0)");
		expect(await running.completed).toBe(true);
		expect(running.cancel()).toBe(0);
		expect(running.detach()()).toBe(0);
	});

	it("runs the scrim from clear to full opacity as a pane covers the one behind", () => {
		const dim = paneAt(0);
		const surface = paneSurface({
			panes: () => ({ front: null, back: null, dim: dim.pane }),
			parallax: () => true,
			motion: slide,
		});

		surface.apply(0.25);
		expect(dim.pane.style.opacity).toBe("0.75");

		surface.animate({ from: 1, to: 0, duration: 540, easing: "linear" });
		expect(dim.animate).toHaveBeenCalledWith(
			[{ opacity: 0 }, { opacity: 1 }],
			expect.objectContaining({ duration: 540 }),
		);
	});

	it("slides the panes without touching their opacity on phones", () => {
		const front = paneAt(0);
		const back = paneAt(0);
		const surface = surfaceOver({ front: front.pane, back: back.pane });

		surface.apply(0.5);
		expect(front.pane.style.transform).toBe("translate3d(50.000%,0,0)");
		expect(front.pane.style.opacity).toBe("");
		expect(back.pane.style.opacity).toBe("");

		surface.animate({ from: 1, to: 0, duration: 540, easing: "linear" });
		expect(front.animate).toHaveBeenCalledWith(
			[
				{ transform: "translate3d(100.000%,0,0)" },
				{ transform: "translate3d(0.000%,0,0)" },
			],
			expect.objectContaining({ duration: 540 }),
		);
	});

	it("fades the front pane in as it travels on a fading platform, animating no opacity on the pane behind", () => {
		const front = paneAt(0);
		const back = paneAt(0);
		const surface = surfaceOver({
			front: front.pane,
			back: back.pane,
			motion: windows,
		});

		surface.apply(0.5);
		expect(front.pane.style.transform).toBe("translate3d(20.000px,0,0)");
		expect(Number(front.pane.style.opacity)).toBe(0.5);

		surface.animate({ from: 1, to: 0, duration: 300, easing: "linear" });
		expect(front.animate).toHaveBeenCalledWith(
			[
				{ transform: "translate3d(40.000px,0,0)", opacity: "0.000" },
				{ transform: "translate3d(0.000px,0,0)", opacity: "1.000" },
			],
			expect.objectContaining({ duration: 300 }),
		);
		expect(back.animate).toHaveBeenCalledWith(
			[
				{ transform: "translate3d(0.000%,0,0)" },
				{ transform: "translate3d(0.000%,0,0)" },
			],
			expect.anything(),
		);
	});

	it("shows a pane in full once it is the one behind, even if it was mid-fade as the front pane", () => {
		const pane = document.createElement("div");
		const other = document.createElement("div");
		surfaceOver({ front: pane, back: other, motion: windows }).apply(1);
		expect(Number(pane.style.opacity)).toBe(0);

		surfaceOver({ front: other, back: pane, motion: windows }).apply(0);

		expect(pane.style.opacity).toBe("1");
		expect(pane.style.transform).toBe("translate3d(0.000%,0,0)");
	});

	it("leaves the scrim clear on a fading platform", () => {
		const dim = paneAt(0);
		const surface = paneSurface({
			panes: () => ({ front: null, back: null, dim: dim.pane }),
			parallax: () => true,
			motion: windows,
		});

		surface.apply(0.25);
		expect(dim.pane.style.opacity).toBe("0");

		surface.animate({ from: 1, to: 0, duration: 300, easing: "linear" });
		expect(dim.animate).toHaveBeenCalledWith(
			[{ opacity: 0 }, { opacity: 0 }],
			expect.anything(),
		);
	});
});

describe("paneSurface rider", () => {
	function riding() {
		const front = paneAt(0);
		const back = paneAt(0);
		const rider = paneAt(0);
		const surface = paneSurface({
			panes: () => ({
				front: front.pane,
				back: back.pane,
				dim: null,
				rider: rider.pane,
			}),
			parallax: () => true,
			motion: slide,
		});
		return { front, back, rider, surface };
	}

	it("moves the rider along with the front pane", () => {
		const { front, back, rider, surface } = riding();

		surface.apply(0.4);

		expect(rider.pane.style.transform).toBe(front.pane.style.transform);
		expect(rider.pane.style.transform).toBe("translate3d(40.000%,0,0)");
		expect(back.pane.style.transform).not.toBe(rider.pane.style.transform);
	});

	it("settles the rider over the front pane's path and lands it with the front", async () => {
		const { front, back, rider, surface } = riding();

		const running = surface.animate({
			from: 0.4,
			to: 1,
			duration: 540,
			easing: "linear",
		});

		expect(rider.animate).toHaveBeenCalledExactlyOnceWith(
			[
				{ transform: "translate3d(40.000%,0,0)" },
				{ transform: "translate3d(100.000%,0,0)" },
			],
			expect.objectContaining({ duration: 540 }),
		);
		front.finish();
		back.finish();
		rider.finish();
		expect(await running.completed).toBe(true);
		expect(rider.pane.style.transform).toBe("translate3d(100.000%,0,0)");
	});
});

describe("frontClearedAtRest", () => {
	function clearing() {
		const front = paneAt(0);
		const back = paneAt(0);
		const surface = frontClearedAtRest({
			surface: surfaceOver({ front: front.pane, back: back.pane }),
			front: () => front.pane,
		});
		return { front, back, surface };
	}

	it("leaves no transform on the front pane once it rests in place", () => {
		const { front, back, surface } = clearing();

		surface.apply(0.5);
		expect(front.pane.style.transform).toBe("translate3d(50.000%,0,0)");

		surface.apply(0);
		expect(front.pane.style.transform).toBe("");
		expect(back.pane.style.transform).toBe("translate3d(-33.000%,0,0)");
	});

	it("clears the front pane's transform when a settle back into place finishes", async () => {
		const { front, back, surface } = clearing();
		const running = surface.animate({
			from: 0.5,
			to: 0,
			duration: 540,
			easing: "linear",
		});

		front.finish();
		back.finish();

		expect(await running.completed).toBe(true);
		expect(front.pane.style.transform).toBe("");
	});

	it("keeps the front pane's transform when a settle ends away from its place, or is stopped", async () => {
		const { front, back, surface } = clearing();
		const committing = surface.animate({
			from: 0.5,
			to: 1,
			duration: 540,
			easing: "linear",
		});
		front.finish();
		back.finish();
		expect(await committing.completed).toBe(true);
		expect(front.pane.style.transform).toBe("translate3d(100.000%,0,0)");

		const canceled = clearing();
		canceled.surface.apply(0.5);
		const stopped = canceled.surface.animate({
			from: 0.5,
			to: 0,
			duration: 540,
			easing: "linear",
		});
		stopped.cancel();
		canceled.front.finish();
		canceled.back.finish();
		expect(await stopped.completed).toBe(false);
		expect(canceled.front.pane.style.transform).toBe(
			"translate3d(50.000%,0,0)",
		);
	});
	it("puts the rider back in place with the front pane", () => {
		const front = paneAt(0);
		const rider = paneAt(0);
		const surface = frontClearedAtRest({
			surface: paneSurface({
				panes: () => ({
					front: front.pane,
					back: null,
					dim: null,
					rider: rider.pane,
				}),
				parallax: () => true,
				motion: slide,
			}),
			front: () => front.pane,
			rider: () => rider.pane,
		});

		surface.apply(0.5);
		expect(rider.pane.style.transform).toBe("translate3d(50.000%,0,0)");

		surface.apply(0);
		expect(rider.pane.style.transform).toBe("");
		expect(front.pane.style.transform).toBe("");
	});
});

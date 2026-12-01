// @vitest-environment jsdom

import { cleanup, render } from "@testing-library/svelte";
import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const reducedMotion = vi.hoisted(() => {
	const query = Object.assign(new EventTarget(), { matches: false });
	const otherQueries = window.matchMedia;
	window.matchMedia = (media) =>
		media.includes("prefers-reduced-motion")
			? (query as unknown as MediaQueryList)
			: otherQueries(media);
	return query;
});

import { VoiceRipples as Model } from "./voice-ripples";
import VoiceRipples from "./VoiceRipples.svelte";

const FRAME_MS = 20;
const SILENT = { outer: 0.878, inner: 0.926 };

const pending = new Map<number, FrameRequestCallback>();
let now = 0;
let requested = 0;

function setReducedMotion(reduced: boolean) {
	reducedMotion.matches = reduced;
	reducedMotion.dispatchEvent(new Event("change"));
	flushSync();
}

function frame(ms = FRAME_MS) {
	now += ms;
	const due = [...pending.values()];
	pending.clear();
	for (const draw of due) draw(now);
}

function frames(ms: number) {
	for (let left = ms; left > 0; left -= FRAME_MS) frame();
}

beforeEach(() => {
	now = 5000;
	requested = 0;
	pending.clear();
	reducedMotion.matches = false;
	vi.spyOn(performance, "now").mockImplementation(() => now);
	vi.stubGlobal("requestAnimationFrame", (draw: FrameRequestCallback) => {
		pending.set(++requested, draw);
		return requested;
	});
	vi.stubGlobal("cancelAnimationFrame", (id: number) => pending.delete(id));
});

afterEach(() => {
	cleanup();
	vi.restoreAllMocks();
	vi.unstubAllGlobals();
});

function show(
	options: {
		drag?: number;
		leaving?: boolean;
		diameter?: number;
		grown?: boolean;
	} = {},
) {
	const voice = { loudness: 0, reads: 0 };
	const props = $state({
		diameter: 44,
		drag: 0,
		leaving: false,
		grown: false,
		loudness: () => {
			voice.reads++;
			return voice.loudness;
		},
		...options,
	});
	const view = render(VoiceRipples, { props });
	flushSync();
	return {
		voice,
		container: view.container,
		unmount: view.unmount,
		change: (changes: Partial<typeof props>) => {
			Object.assign(props, changes);
			flushSync();
		},
	};
}

const svg = () => document.querySelector('[data-slot="voice-ripples"]');
const paths = () => [...document.querySelectorAll("path")];

function scales() {
	const [outer, inner] = paths().map((path) => {
		const [, scale] =
			/^scale\((\d\.\d{4})\)$/.exec(path.getAttribute("transform")!) ??
			[];
		return Number(scale);
	});
	return { outer: outer!, inner: inner! };
}

function expectScales({ outer, inner }: { outer: number; inner: number }) {
	expect(scales().outer).toBeCloseTo(outer, 3);
	expect(scales().inner).toBeCloseTo(inner, 3);
}

const shrunk = (share: number) => ({
	outer: SILENT.outer * share,
	inner: SILENT.inner * share,
});

describe("what it draws", () => {
	it("is a fainter layer over a stronger one in the accent color", () => {
		show();

		expect(svg()!.classList).toContain("fill-primary");
		expect(
			paths().map((path) => [
				path.parentElement,
				path.getAttribute("fill-opacity"),
			]),
		).toEqual([
			[svg(), "0.3"],
			[svg(), "0.15"],
		]);
	});

	it("measures in button radii around the center, beyond its own edges", () => {
		const { change } = show({ diameter: 44 });
		const size = () =>
			["width", "height"].map((side) => svg()!.getAttribute(side));

		expect(svg()!.getAttribute("viewBox")).toBe("-1000 -1000 2000 2000");
		expect(svg()!.classList).toContain("overflow-visible");
		expect(size()).toEqual(["44", "44"]);
		change({ diameter: 60 });
		expect(size()).toEqual(["60", "60"]);
	});

	it("shows the outer layer's shape first and the inner one's over it", () => {
		vi.spyOn(Math, "random").mockReturnValue(0.25);
		const model = new Model({ random: () => 0.25 });
		show();
		frame();
		model.advance({ elapsedMs: FRAME_MS, loudness: 0 });

		expect(paths().map((path) => path.getAttribute("d"))).toEqual([
			model.outer.path,
			model.inner.path,
		]);
	});

	it("draws nothing before the first frame", () => {
		show();

		expect(paths().map((path) => path.hasAttribute("d"))).toEqual([
			false,
			false,
		]);
	});

	it("can be neither touched, focused nor announced", () => {
		const { container } = show();
		frames(200);

		expect(svg()!.getAttribute("aria-hidden")).toBe("true");
		expect(svg()!.classList).toContain("pointer-events-none");
		expect(
			container.querySelectorAll(
				"[tabindex], [role], [aria-label], [aria-live], title, desc, text, button, a",
			),
		).toHaveLength(0);
		expect(container.textContent.trim()).toBe("");
	});
});

describe("the loop", () => {
	it("asks for one frame at a time and changes the shapes in each", () => {
		show();
		const shapes = new Set<string>();

		for (let time = 1; time <= 40; time++) {
			expect(requested).toBe(time);
			expect(pending.size).toBe(1);
			frame();
			for (const path of paths()) shapes.add(path.getAttribute("d")!);
		}

		expect(shapes.size).toBeGreaterThan(70);
	});

	it("reads the loudness in every frame and grows with it", () => {
		const { voice } = show();
		frames(400);
		expect(voice.reads).toBe(400 / FRAME_MS);
		expectScales(SILENT);

		voice.loudness = 1;
		frames(100);
		expect(voice.reads).toBe(500 / FRAME_MS);
		expectScales({
			outer: 0.878 + (0.8 * 100) / 205,
			inner: 0.926 + (0.8 * 100) / 320,
		});
		frames(400);
		expectScales({ outer: 1.678, inner: 1.726 });
	});

	it("asks a replaced loudness from the next frame on", () => {
		const { voice, change } = show();
		frames(400);
		const replaced = vi.fn(() => 1);

		change({ loudness: replaced });
		frames(400);

		expect(replaced).toHaveBeenCalledTimes(400 / FRAME_MS);
		expect(voice.reads).toBe(400 / FRAME_MS);
		expectScales({ outer: 1.678, inner: 1.726 });
	});

	it("goes on undisturbed when its props change", () => {
		const { change } = show();
		frames(400);

		change({ drag: 0.2, diameter: 50 });

		expect(requested).toBe(400 / FRAME_MS + 1);
		expect(pending.size).toBe(1);
		frame();
		expectScales(SILENT);
	});

	it("stops when it goes away", () => {
		const { voice, unmount } = show();
		frames(100);

		unmount();

		expect(pending.size).toBe(0);
		frames(100);
		expect(voice.reads).toBe(100 / FRAME_MS);
	});
});

describe("appearing", () => {
	it("starts from nothing when it mounts and slows down over 400 ms", () => {
		show();
		frame(0);
		expectScales(shrunk(0));

		frames(100);
		expectScales(shrunk(1 - 0.75 ** 3));
		frames(200);
		expectScales(shrunk(1 - 0.25 ** 3));
		frames(100);
		expectScales(SILENT);
	});

	it("is grown from its first frame when it takes over a recording", () => {
		show({ grown: true });

		frame(0);

		expectScales(SILENT);
	});

	it("bears a first frame that began before it mounted", () => {
		show();

		frame(-8);
		expectScales(shrunk(0));

		frames(100);
		expectScales(shrunk(1 - 0.75 ** 3));
	});

	it("resumes smoothly after a freeze", () => {
		show();

		frame(90_000);

		expectScales(shrunk(1 - 0.75 ** 3));
	});
});

describe("sliding to cancel", () => {
	it("shrinks the layers past 30% and follows the finger back", () => {
		const { change } = show();
		frames(400);

		for (const [drag, share] of [
			[0.3, 1],
			[0.65, 0.5],
			[1, 0],
			[0.825, 0.25],
			[0.65, 0.5],
			[0, 1],
		] as const) {
			change({ drag });
			frame();
			expectScales(shrunk(share));
		}
		expect(pending.size).toBe(1);
	});
});

describe("leaving", () => {
	function leave(shownMs: number) {
		const view = show();
		frames(shownMs);
		view.change({ leaving: true });
		const sizes = [scales().outer];
		for (let ms = 0; ms < 100; ms += FRAME_MS) {
			expect(pending.size).toBe(1);
			frame();
			sizes.push(scales().outer);
		}
		return { ...view, sizes };
	}

	it("shrinks the layers to nothing within 100 ms and stops the loop", () => {
		const { sizes } = leave(400);

		expect(sizes.map((size) => size / SILENT.outer)).toEqual(
			[1, 0.8, 0.6, 0.4, 0.2, 0].map((share) => expect.closeTo(share, 3)),
		);
		expectScales(shrunk(0));
		expect(pending.size).toBe(0);
		expect(requested).toBe(500 / FRAME_MS);
	});

	it("only ever shrinks, even when it was still appearing or the voice rises", () => {
		const { voice, change } = show();
		frames(60);
		voice.loudness = 1;
		change({ leaving: true });
		let size = scales().outer;

		for (let ms = 0; ms < 100; ms += FRAME_MS) {
			frame();
			expect(scales().outer).toBeLessThan(size);
			size = scales().outer;
		}
		expect(size).toBe(0);
	});

	it("ends after a single frame that comes late", () => {
		const { change } = show();
		frames(400);

		change({ leaving: true });
		frame(700);

		expectScales(shrunk(0));
		expect(pending.size).toBe(0);
	});

	it("goes through with it once it began", () => {
		const { change } = show();
		frames(400);
		change({ leaving: true });
		frame();

		change({ leaving: false });
		frames(80);

		expectScales(shrunk(0));
		expect(pending.size).toBe(0);
	});

	it("never asks for a frame when it is leaving from the start", () => {
		show({ leaving: true });

		expect(requested).toBe(0);
		expect(paths().map((path) => path.hasAttribute("d"))).toEqual([
			false,
			false,
		]);
	});

	it("is over for good, even when reduced motion comes and goes", () => {
		leave(400);
		const before = requested;

		setReducedMotion(true);
		setReducedMotion(false);

		expect(requested).toBe(before);
		expect(paths().map((path) => path.hasAttribute("d"))).toEqual([
			false,
			false,
		]);
	});
});

describe("reduced motion", () => {
	it("shows nothing and asks for no frames", () => {
		setReducedMotion(true);

		const { container, voice } = show();

		expect(container.querySelector("*")).toBeNull();
		expect(requested).toBe(0);
		expect(voice.reads).toBe(0);
	});

	it("removes the layers and stops the loop when it turns on", () => {
		const { container } = show();
		frames(100);
		expect(pending.size).toBe(1);

		setReducedMotion(true);

		expect(container.querySelector("*")).toBeNull();
		expect(pending.size).toBe(0);
	});

	it("lets the layers appear when it turns off", () => {
		setReducedMotion(true);
		const { voice } = show();

		setReducedMotion(false);

		expect(pending.size).toBe(1);
		frame(0);
		expectScales(shrunk(0));
		frames(400);
		expectScales(SILENT);
		expect(voice.reads).toBe(1 + 400 / FRAME_MS);
	});
});

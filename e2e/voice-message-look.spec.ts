import { expect, type Page, test } from "@playwright/test";

import { DEV_SERVER_URL } from "../playwright.config";
import {
	afterTwoFrames,
	animationsFinished,
	commandCenterShortcut,
	DEMO_CONVERSATION,
	FIRST_ROUTE_COMPILE_MS,
} from "./support/app";
import { MESSAGE, WIDE } from "./support/chat-stack";
import { restingToast, showRestingToast } from "./support/toast";
import {
	boxOf,
	COMPOSER,
	opacityOf,
	RECORDER,
	rises,
	VoiceComposer,
} from "./support/voice-recorder";

const PHONE = { width: 420, height: 800 };
const COMPOSER_HEIGHT = 44;
const RECORDING_DIAMETER = 1.5 * COMPOSER_HEIGHT;
const CANCEL_DIAMETER = 1.1 * COMPOSER_HEIGHT;
const SENT_DIAMETER = 1.65 * COMPOSER_HEIGHT;
const LOCK_DRAG_PX = 60;
const CANCEL_DRAG_PX = 200;
const AXIS_SLOP_PX = 20;
const CANCEL_TRAVEL_PX = CANCEL_DRAG_PX - AXIS_SLOP_PX;
const BOUNCE_DIAMETER = 0.9 * RECORDING_DIAMETER;
const GROW_MS = 88;
const BOUNCE_MS = 150;
const ENTER_MS = 300;
const STEP_MS = 50;
const HINT_GAP_PX = 8;
const DISC = '[data-slot="voice-recorder-disc"]';
const DOT = '[data-slot="voice-recording-dot"]';
const SELECTORS = { recorder: RECORDER, disc: DISC };
const QUOTE = '[data-slot="message-quote"]';

test.use({ baseURL: DEV_SERVER_URL, viewport: PHONE });
test.describe.configure({ timeout: FIRST_ROUTE_COMPILE_MS + 60_000 });

type Frame = { width: number; fill: number };

declare global {
	interface Window {
		__recorderAnimations: Animation[];
		__holdRecorderAnimations: boolean;
	}
}

async function recordAnimations(page: Page): Promise<void> {
	await page.addInitScript((animated) => {
		window.__recorderAnimations = [];
		window.__holdRecorderAnimations = false;
		HTMLElement.prototype.animate = function (...args) {
			const animation = Element.prototype.animate.apply(this, args);
			if (this.matches(animated)) {
				window.__recorderAnimations.push(animation);
				if (window.__holdRecorderAnimations) animation.pause();
			}
			return animation;
		};
	}, `${RECORDER}, ${DISC}`);
}

function replayAnimations(page: Page): Promise<Frame[]> {
	return page.evaluate((selectors) => {
		const animations = window.__recorderAnimations.splice(0);
		const recorder = document.querySelector(selectors.recorder)!;
		const disc = recorder.querySelector(selectors.disc)!;
		const duration = Math.max(
			...animations.map(({ effect }) =>
				Number(effect!.getComputedTiming().endTime),
			),
		);
		for (const animation of animations) animation.pause();
		return Array.from({ length: duration + 1 }, (_, at) => {
			for (const animation of animations) animation.currentTime = at;
			return {
				width: recorder.getBoundingClientRect().width,
				fill: Number(getComputedStyle(disc).opacity),
			};
		});
	}, SELECTORS);
}

function expectEaseOut(values: number[]): void {
	const first = values[0]!;
	const last = values.at(-1)!;
	const halfway = values[Math.floor(values.length / 2)]!;
	expect(Math.abs(halfway - first)).toBeGreaterThan(Math.abs(last - halfway));
}

function frontLayer(
	page: Page,
	at: { x: number; y: number; layers: string[] },
): Promise<string | undefined> {
	return page.evaluate(({ x, y, layers }) => {
		const hit = document.elementFromPoint(x, y);
		return layers.find((layer) => hit?.closest(layer));
	}, at);
}

function layersAroundRecorder(page: Page): Promise<string[]> {
	return page.evaluate((selector) => {
		const { x, y, width } = document
			.querySelector(selector)!
			.getBoundingClientRect();
		const layers = Array.from({ length: 24 }, (_, step) => {
			const angle = (step / 24) * 2 * Math.PI;
			const radius = width / 2 - 1;
			const hit = document.elementFromPoint(
				x + width / 2 + radius * Math.cos(angle),
				y + width / 2 + radius * Math.sin(angle),
			);
			return hit === null
				? "outside the screen"
				: (hit.closest("[data-slot]")?.getAttribute("data-slot") ??
						hit.outerHTML);
		});
		return [...new Set(layers)].sort();
	}, RECORDER);
}

test("the circle grows, bounces back once within 300ms and leaves in 50 + 50ms without any", async ({
	page,
}) => {
	await recordAnimations(page);
	const voice = await VoiceComposer.open(page);
	await voice.recordLocked();

	const enter = await replayAnimations(page);
	expect(enter).toHaveLength(ENTER_MS + 1);
	const widths = enter.map(({ width }) => width);
	const grown = widths.slice(0, GROW_MS + 1);
	const bounced = widths.slice(GROW_MS, BOUNCE_MS + 1);
	const settled = widths.slice(BOUNCE_MS);
	expect(grown[0]).toBeCloseTo(COMPOSER_HEIGHT, 0);
	expect(grown.at(-1)).toBeCloseTo(RECORDING_DIAMETER, 0);
	expect(settled[0]).toBeCloseTo(BOUNCE_DIAMETER, 0);
	expect(settled.at(-1)).toBeCloseTo(RECORDING_DIAMETER, 0);
	expect(Math.max(...widths), "never overshoots").toBeLessThan(
		RECORDING_DIAMETER + 0.1,
	);
	expect(rises(grown.slice(0, -1)), "grows").toBe(true);
	expect(rises(bounced.slice(1).reverse()), "bounces back").toBe(true);
	expect(rises(settled.slice(1)), "settles").toBe(true);
	expectEaseOut(grown);
	expectEaseOut(settled);
	const fills = enter.map(({ fill }) => fill);
	expect(fills[0]).toBe(0);
	expect(fills.at(-1)).toBe(1);
	expect(rises(fills), "fills in").toBe(true);
	expect(fills.indexOf(1), "fills while it grows").toBe(GROW_MS);
	expectEaseOut(fills.slice(0, GROW_MS + 1));

	await page.evaluate(() => (window.__holdRecorderAnimations = true));
	await voice.press(voice.sendButton);
	await expect
		.poll(() => page.evaluate(() => window.__recorderAnimations.length))
		.toBeGreaterThan(1);
	const exit = await replayAnimations(page);
	expect(exit).toHaveLength(2 * STEP_MS + 1);
	const expanding = exit.slice(0, STEP_MS + 1);
	const collapsing = exit.slice(STEP_MS);
	const expandingWidths = expanding.map(({ width }) => width);
	const collapsingWidths = collapsing.map(({ width }) => width);
	expect(expandingWidths[0]).toBeCloseTo(RECORDING_DIAMETER, 0);
	expect(expandingWidths.at(-1)).toBeCloseTo(SENT_DIAMETER, 0);
	expect(rises(expandingWidths), "expands").toBe(true);
	expectEaseOut(expandingWidths);
	expect(collapsingWidths.at(-1)).toBeCloseTo(COMPOSER_HEIGHT, 0);
	expect(rises(collapsingWidths.toReversed()), "collapses").toBe(true);
	expectEaseOut(collapsingWidths);
	expect(expanding.every(({ fill }) => fill === 1)).toBe(true);
	expect(collapsing.at(-1)!.fill).toBe(0);
	expectEaseOut(collapsing.map(({ fill }) => fill));
});

test("the circle follows the finger sideways and shrinks while the hint stays centered before it", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	const landing = await voice.recordHolding();
	const origin = (await boxOf(voice.recorder)).center;
	const hint = voice.hint;

	for (const finger of [0, AXIS_SLOP_PX, AXIS_SLOP_PX + 1, 60, 120]) {
		const drag = Math.max(finger - AXIS_SLOP_PX, 0);
		await voice.fingers.move({
			1: { x: landing.x - finger, y: landing.y },
		});
		await afterTwoFrames(page);

		const [circle, stopwatch, label] = await Promise.all([
			boxOf(voice.recorder),
			boxOf(voice.stopwatch),
			boxOf(hint),
		]);
		expect(circle.center.x).toBeCloseTo(origin.x - drag, 0);
		expect(circle.center.y).toBeCloseTo(origin.y, 0);
		expect(circle.width).toBeCloseTo(
			RECORDING_DIAMETER -
				(RECORDING_DIAMETER - CANCEL_DIAMETER) *
					(drag / CANCEL_TRAVEL_PX),
			0,
		);
		expect(
			Math.abs(label.center.x - (stopwatch.right + circle.x) / 2),
			`hint offset at ${finger}px`,
		).toBeLessThanOrEqual(1);
	}
	await voice.fingers.lift({ id: 1 });
});

for (const { direction, path } of [
	{ direction: "left", path: undefined },
	{ direction: "right", path: `${DEMO_CONVERSATION}?locale=ar-XB` },
] as const)
	test(`a hint dragged ${direction} into too little room keeps its start`, async ({
		page,
	}) => {
		const voice = await VoiceComposer.open(page, { path });
		const hint = voice.bar.locator("svg").locator("..");
		const landing = await voice.recordHolding();
		const x = landing.x + (direction === "left" ? -199 : 199);

		await voice.fingers.move({ 1: { x, y: landing.y } });
		await afterTwoFrames(page);

		const [circle, stopwatch, label] = await Promise.all([
			boxOf(voice.recorder),
			boxOf(voice.stopwatch),
			boxOf(hint),
		]);
		const [room, gap] =
			direction === "left"
				? [circle.x - stopwatch.right, label.x - stopwatch.right]
				: [stopwatch.x - circle.right, stopwatch.x - label.right];
		expect(label.width, "does not fit").toBeGreaterThan(
			room - 2 * HINT_GAP_PX,
		);
		expect(gap).toBeCloseTo(HINT_GAP_PX, 0);
		await voice.fingers.lift({ id: 1 });
	});

test("touches reach the circle only once it is locked", async ({ page }) => {
	const voice = await VoiceComposer.open(page);
	const { x, y } = await voice.recordHolding();
	const layers = [RECORDER, COMPOSER];
	expect(await frontLayer(page, { x, y, layers })).toBe(COMPOSER);

	await voice.fingers.move({ 1: { x, y: y - LOCK_DRAG_PX } });
	await voice.cancelButton.waitFor();

	expect(await frontLayer(page, { x, y, layers })).toBe(RECORDER);
	await voice.fingers.lift({ id: 1 });
});

test("the stopwatch keeps its width and its dot is 40% of its height", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	await voice.recordLocked();
	const dot = voice.bar.locator(DOT);

	const measured = await voice.stopwatch.evaluate(
		(stopwatch) =>
			new Promise<{ widths: number[]; texts: string[] }>((resolve) => {
				const widths = new Set<number>();
				const texts = new Set<string>();
				const read = () => {
					widths.add(stopwatch.getBoundingClientRect().width);
					texts.add(stopwatch.textContent.trim());
					if (texts.size === 12)
						resolve({ widths: [...widths], texts: [...texts] });
					else requestAnimationFrame(read);
				};
				read();
			}),
	);

	expect(measured.widths).toHaveLength(1);
	await expect(voice.stopwatch).toHaveCSS(
		"font-variant-numeric",
		"tabular-nums",
	);
	for (const text of measured.texts) expect(text).toMatch(/^0:0\d,\d$/);
	expect(
		await dot.evaluate((element) =>
			Number.parseFloat(getComputedStyle(element).width),
		),
	).toBeCloseTo(0.4 * (await boxOf(voice.stopwatch)).height, 0);
	expect(
		await dot.evaluate((element) => {
			const { backgroundColor } = getComputedStyle(element);
			const [pulse] = element.getAnimations();
			const effect = pulse!.effect as KeyframeEffect;
			const { duration, direction, easing } = effect.getComputedTiming();
			const { opacity, scale } = effect.getKeyframes().at(-1)!;
			return {
				backgroundColor,
				duration,
				direction,
				easing,
				opacity,
				scale,
			};
		}),
	).toEqual({
		backgroundColor: "oklch(0.577 0.245 27.325)",
		duration: 500,
		direction: "alternate",
		easing: "linear",
		opacity: "0.4",
		scale: "0.9",
	});
});

test("a full recording has a steady green dot of its first size and no ripples", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	await voice.recordHolding();
	const dot = page.locator('[data-slot="voice-recording-dot"]');

	await voice.emit({ type: "limit" });
	await animationsFinished(voice.recorder, { subtree: true });

	expect(
		await dot.evaluate((element) => {
			const { backgroundColor, opacity, scale, width } =
				getComputedStyle(element);
			const animations = element.getAnimations().length;
			return { backgroundColor, opacity, scale, width, animations };
		}),
	).toEqual({
		backgroundColor: "oklch(0.627 0.194 149.214)",
		opacity: "1",
		scale: "none",
		width: "8px",
		animations: 0,
	});
	await expect
		.poll(() =>
			page
				.locator('[data-slot="voice-ripples"] path')
				.evaluateAll((paths) =>
					paths.map((path) => path.getBoundingClientRect().width),
				),
		)
		.toEqual([0, 0]);
	await expect(page.locator('[data-slot="voice-lock-hint"]')).toHaveCount(0);
	expect((await boxOf(voice.recorder)).width).toBeCloseTo(
		RECORDING_DIAMETER,
		0,
	);
	await voice.fingers.lift({ id: 1 });
	await expect(voice.recorder).toHaveCount(1);
});

function fadesOfNextSwap(
	page: Page,
): Promise<{ bar: unknown[]; composer: unknown[] }> {
	return page.evaluate(
		([bar, composer]) =>
			new Promise((resolve) => {
				const fades = (element: Element) =>
					element
						.getAnimations()
						.map(({ effect }) => effect!.getTiming().duration)
						.filter((duration) => duration !== 0);
				const beforeNextFrame = async () => {
					for (let turn = 0; turn < 5; turn++)
						await Promise.resolve();
				};
				const observer = new MutationObserver(() => {
					const recordingBar = document.querySelector(bar);
					if (recordingBar === null) return;
					observer.disconnect();
					const text = document
						.querySelector(`${composer} textarea`)!
						.closest(".transition-opacity")!;
					void beforeNextFrame().then(() =>
						resolve({
							bar: fades(recordingBar),
							composer: fades(text),
						}),
					);
				});
				observer.observe(document.querySelector(composer)!, {
					childList: true,
					subtree: true,
					attributeFilter: ["inert"],
				});
			}),
		['[data-slot="voice-recording-bar"]', COMPOSER] as const,
	);
}

test("the recording bar starts to come and go in the very frame the composer does", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	const field = page.locator('[data-slot="message-composer-field"]');
	const background = () =>
		field.evaluate((element) => getComputedStyle(element).backgroundImage);
	const idleBackground = await background();
	expect(idleBackground).toContain("gradient");

	const coming = fadesOfNextSwap(page);
	await voice.recordLocked();
	expect(await coming).toEqual({ bar: [150], composer: [150] });
	expect(await background()).toBe(idleBackground);

	const going = fadesOfNextSwap(page);
	await voice.press(voice.cancelButton);
	expect(await going).toEqual({ bar: [150], composer: [150] });
	expect(await background()).toBe(idleBackground);
	expect(
		await page
			.locator(`${COMPOSER} textarea`)
			.evaluate((element) => getComputedStyle(element).backgroundColor),
	).toBe("rgba(0, 0, 0, 0)");
});

test("everything in the composer but the reply preview fades while recording", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	await page.locator(MESSAGE).last().click({ button: "right" });
	await page.getByRole("menuitem", { name: "Reply" }).click();
	const cancelReply = page.getByRole("button", { name: "Cancel reply" });
	await cancelReply.waitFor();
	await animationsFinished(page.locator(COMPOSER), { subtree: true });
	const composer = await boxOf(page.locator(COMPOSER));
	const microphone = await boxOf(voice.microphone);
	const faded = [
		page.locator(`${COMPOSER} textarea`),
		page.locator(`${COMPOSER} button[aria-label="GIFs and stickers"]`),
		page.locator(`${COMPOSER} button[aria-label="Add attachment"]`),
		voice.microphone,
	];
	await voice.recordLocked();

	for (const part of faded) await expect.poll(() => opacityOf(part)).toBe(0);
	expect(await opacityOf(cancelReply)).toBe(1);
	expect(await boxOf(page.locator(COMPOSER))).toEqual(composer);
	expect(await boxOf(voice.microphone)).toEqual(microphone);
	await expect(voice.stopwatch).toBeVisible();

	await voice.press(voice.cancelButton);
	for (const part of faded) await expect.poll(() => opacityOf(part)).toBe(1);
});

test("a reply armed before the recording stays in sight and goes out with it", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	await page.locator(MESSAGE).last().click({ button: "right" });
	await page.getByRole("menuitem", { name: "Reply" }).click();
	const cancelReply = page.getByRole("button", { name: "Cancel reply" });
	await cancelReply.waitFor();
	await voice.recordLocked();
	const quotes = page.locator(QUOTE);
	const quotesBefore = await quotes.count();

	expect(await opacityOf(cancelReply)).toBe(1);
	await voice.press(voice.sendButton);

	await expect(quotes).toHaveCount(quotesBefore + 1);
	expect(await voice.commands()).toContain("voice_upload");
	await expect(cancelReply).toHaveCount(0);
});

test("a reply armed during the recording shows above it and goes out with it", async ({
	page,
}) => {
	await page.setViewportSize(WIDE);
	const voice = await VoiceComposer.open(page, { platform: "macos" });
	await voice.recordLocked();
	const circle = await boxOf(voice.recorder);
	const quotes = page.locator(QUOTE);
	const quotesBefore = await quotes.count();

	await page
		.locator(MESSAGE)
		.last()
		.dblclick({ position: { x: 4, y: 4 } });

	const cancelReply = page.getByRole("button", { name: "Cancel reply" });
	await cancelReply.waitFor();
	await expect.poll(() => opacityOf(cancelReply)).toBe(1);
	expect((await boxOf(cancelReply)).bottom).toBeLessThanOrEqual(
		(await boxOf(voice.bar)).y,
	);
	expect((await boxOf(voice.recorder)).center).toEqual(circle.center);
	await voice.press(voice.sendButton);
	await expect(quotes).toHaveCount(quotesBefore + 1);
	await expect(cancelReply).toHaveCount(0);
});

test("the Cancel reply button is out from under the circle while recording", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	await page.locator(MESSAGE).last().click({ button: "right" });
	await page.getByRole("menuitem", { name: "Reply" }).click();
	const cancelReply = page.getByRole("button", { name: "Cancel reply" });
	await cancelReply.waitFor();
	await voice.recordLocked();

	const { center } = await boxOf(cancelReply);
	expect(
		await page.evaluate(
			({ x, y }) =>
				document
					.elementFromPoint(x, y)
					?.closest("button")
					?.getAttribute("aria-label"),
			center,
		),
	).toBe("Cancel reply");
	await voice.press(cancelReply);
	await expect(cancelReply).toHaveCount(0);
	await expect(voice.recorder).toHaveCount(1);
});

for (const { layout, viewport } of [
	{ layout: "phone", viewport: PHONE },
	{ layout: "split", viewport: WIDE },
])
	test(`nothing of the ${layout} layout but the safe-area strip and the screen's edge covers or clips the circle`, async ({
		page,
	}) => {
		await page.setViewportSize(viewport);
		const voice = await VoiceComposer.open(page);
		await voice.recordLocked();
		const [circle, composer] = await Promise.all([
			boxOf(voice.recorder),
			boxOf(page.locator(COMPOSER)),
		]);

		expect(circle.width).toBeCloseTo(RECORDING_DIAMETER, 0);
		expect(circle.y).toBeLessThan(composer.y);
		expect(
			(await layersAroundRecorder(page)).filter(
				(layer) =>
					layer !== "outside the screen" &&
					layer !== "safe-area-strip",
			),
		).toEqual(["voice-recorder-disc"]);
	});

test("the navigation bar of the split layout stays behind the circle and its ripples", async ({
	page,
}) => {
	await page.setViewportSize(WIDE);
	const voice = await VoiceComposer.open(page);
	await voice.recordHolding();

	const [circle, hint, bar] = await Promise.all(
		[RECORDER, '[data-slot="voice-lock-hint"]', '[data-slot="navbar"]'].map(
			(part) =>
				page.locator(part).evaluate((element) => {
					let layer: Element = element;
					while (getComputedStyle(layer).position !== "fixed")
						layer = layer.parentElement!;
					return Number(getComputedStyle(layer).zIndex);
				}),
		),
	);

	expect(circle).toBeGreaterThan(bar!);
	expect(hint).toBeGreaterThan(circle!);
	await voice.fingers.lift({ id: 1 });
});

test("a toast stays in front of the circle it reaches", async ({ page }) => {
	const voice = await VoiceComposer.open(page);
	await voice.recordLocked();

	const toast = await boxOf(
		await showRestingToast({ page, edge: "bottom", label: "Probe" }),
	);

	const circle = await boxOf(voice.recorder);
	const overlap = {
		left: Math.max(toast.x, circle.x),
		right: Math.min(toast.right, circle.right),
		top: Math.max(toast.y, circle.y),
		bottom: Math.min(toast.bottom, circle.bottom),
	};
	expect(overlap.right - overlap.left).toBeGreaterThan(0);
	expect(overlap.bottom - overlap.top).toBeGreaterThan(0);
	expect(
		await frontLayer(page, {
			x: (overlap.left + overlap.right) / 2,
			y: (overlap.top + overlap.bottom) / 2,
			layers: ["[data-sonner-toaster]", RECORDER],
		}),
	).toBe("[data-sonner-toaster]");
});

test("a dialog that would cover the recording ends it with a toast", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page, { platform: "macos" });
	await voice.recordLocked();

	await page.keyboard.press(await commandCenterShortcut(page));

	await page.getByRole("combobox").waitFor();
	await restingToast({ page, label: "Recording was interrupted" });
	await expect(voice.recorder).toHaveCount(0);
	await expect(voice.bar).toHaveCount(0);
	expect((await voice.commands()).slice(-2)).toEqual([
		"voice_begin",
		"voice_cancel",
	]);
	expect(await voice.sentMessages()).toEqual([]);
});

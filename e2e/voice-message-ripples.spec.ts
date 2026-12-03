import { expect, type Page, test } from "@playwright/test";

import { DEV_SERVER_URL } from "../playwright.config";
import { afterTwoFrames, FIRST_ROUTE_COMPILE_MS } from "./support/app";
import { boxOf, RECORDER, VoiceComposer } from "./support/voice-recorder";

const RIPPLES = '[data-slot="voice-ripples"]';
const FULL_LOUDNESS_RMS = 3600;
const CANCEL_DRAG_PX = 200;

test.use({ baseURL: DEV_SERVER_URL, viewport: { width: 420, height: 800 } });
test.describe.configure({ timeout: FIRST_ROUTE_COMPILE_MS + 60_000 });

function reach(page: Page): Promise<number[]> {
	return page.evaluate(
		([ripples, recorder]) => {
			const circle = document
				.querySelector(recorder)!
				.getBoundingClientRect();
			return [...document.querySelectorAll(`${ripples} path`)].map(
				(path) => path.getBoundingClientRect().width / circle.width,
			);
		},
		[RIPPLES, RECORDER] as const,
	);
}

async function expectReach(
	page: Page,
	{ least, most }: { least: number; most: number },
): Promise<void> {
	await expect
		.poll(async () =>
			(await reach(page)).map((layer) => layer >= least && layer <= most),
		)
		.toEqual([true, true]);
}

test("two ripples hug the circle in silence and swell with the voice", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	await voice.recordHolding();

	await expectReach(page, { least: 1.03, most: 1.3 });
	await voice.emit({ type: "level", rms: FULL_LOUDNESS_RMS });
	await expectReach(page, { least: 1.85, most: 2.45 });
	await voice.emit({ type: "level", rms: 10 * FULL_LOUDNESS_RMS });
	await page.waitForTimeout(400);
	await expectReach(page, { least: 1.85, most: 2.45 });
	await voice.emit({ type: "level", rms: 0 });
	await expectReach(page, { least: 1.03, most: 1.3 });
	await voice.fingers.lift({ id: 1 });
});

test("the ripples never hold still and lie behind the circle, letting touches through", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	const { x, y } = await voice.recordHolding();
	await voice.emit({ type: "level", rms: FULL_LOUDNESS_RMS });
	await expectReach(page, { least: 1.85, most: 2.45 });
	const shapes = () =>
		page
			.locator(`${RIPPLES} path`)
			.evaluateAll((paths) =>
				paths.map((path) => path.getAttribute("d")),
			);

	const before = await shapes();
	await afterTwoFrames(page);
	const after = await shapes();

	expect(before).toHaveLength(2);
	expect(after[0]).not.toBe(before[0]);
	expect(after[1]).not.toBe(before[1]);
	expect(
		await page.evaluate(
			([x, y, ripples]) =>
				document.elementFromPoint(x, y)?.closest(ripples) ?? null,
			[x - 55, y, RIPPLES] as const,
		),
	).toBeNull();
	expect(
		await page.evaluate(
			([ripples, disc]) =>
				document
					.querySelector(ripples)!
					.compareDocumentPosition(document.querySelector(disc)!) &
				Node.DOCUMENT_POSITION_FOLLOWING,
			[RIPPLES, '[data-slot="voice-recorder-disc"]'] as const,
		),
	).toBe(await page.evaluate(() => Node.DOCUMENT_POSITION_FOLLOWING));
	await voice.fingers.lift({ id: 1 });
});

test("the lock hint stays above even the loudest ripples", async ({ page }) => {
	const voice = await VoiceComposer.open(page);
	await voice.recordHolding();
	await voice.emit({ type: "level", rms: FULL_LOUDNESS_RMS });
	await expectReach(page, { least: 1.85, most: 2.45 });

	const front = await page.evaluate(
		([hint, ripples]) => {
			const pill = document.querySelector<HTMLElement>(hint)!;
			const wave = document.querySelector<SVGElement>(ripples)!;
			pill.style.pointerEvents = "auto";
			wave.style.pointerEvents = "auto";
			const { left, width, bottom } = pill.getBoundingClientRect();
			const [x, y] = [left + width / 2, bottom - 3];
			const layers = document.elementsFromPoint(x, y);
			pill.style.pointerEvents = "";
			wave.style.pointerEvents = "";
			const depth = (selector: string) =>
				layers.findIndex((layer) => layer.closest(selector) !== null);
			return { hint: depth(hint), ripples: depth(ripples) };
		},
		['[data-slot="voice-lock-hint"]', RIPPLES] as const,
	);

	expect(front.hint).toBe(0);
	expect(front.ripples).toBeGreaterThan(0);
	await voice.fingers.lift({ id: 1 });
});

test("the ripples travel with the circle and shrink away as it slides", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	const { x, y } = await voice.recordHolding();
	await voice.emit({ type: "level", rms: FULL_LOUDNESS_RMS });
	await expectReach(page, { least: 1.85, most: 2.45 });

	await voice.fingers.move({ 1: { x: x - CANCEL_DRAG_PX + 10, y } });
	await afterTwoFrames(page);
	await expectReach(page, { least: 0, most: 0.4 });
	const ripples = await boxOf(page.locator(RIPPLES));
	const circle = await boxOf(voice.recorder);
	expect(ripples.center.x).toBeCloseTo(circle.center.x, 0);
	expect(ripples.center.y).toBeCloseTo(circle.center.y, 0);

	await voice.fingers.move({ 1: { x, y } });
	await expectReach(page, { least: 1.85, most: 2.45 });
	await voice.fingers.lift({ id: 1 });
	await expect(page.locator(RIPPLES)).toHaveCount(0);
});

test("nothing ripples for someone who prefers reduced motion", async ({
	page,
}) => {
	await page.emulateMedia({ reducedMotion: "reduce" });
	const voice = await VoiceComposer.open(page);
	await voice.recordHolding();
	await voice.emit({ type: "level", rms: FULL_LOUDNESS_RMS });

	await afterTwoFrames(page);

	await expect(voice.recorder).toHaveCount(1);
	await expect(page.locator(RIPPLES)).toHaveCount(0);
	await voice.fingers.lift({ id: 1 });
});

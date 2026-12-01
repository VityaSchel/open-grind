import { expect, test } from "@playwright/test";

import { DEV_SERVER_URL } from "../playwright.config";
import { afterTwoFrames, FIRST_ROUTE_COMPILE_MS } from "./support/app";
import { MESSAGE } from "./support/chat-stack";
import {
	boxOf,
	opacityOf,
	rises,
	VoiceComposer,
} from "./support/voice-recorder";

const PHONE = { width: 420, height: 800 };
const LOCK_DRAG_PX = 60;
const CANCEL_DRAG_PX = 200;
const AXIS_SLOP_PX = 20;
const LOCK_TRAVEL_PX = LOCK_DRAG_PX - AXIS_SLOP_PX;
const LOCK_HINT_GAP = 12;
const LOCK_HINT = '[data-slot="voice-lock-hint"]';

test.use({ baseURL: DEV_SERVER_URL, viewport: PHONE });
test.describe.configure({ timeout: FIRST_ROUTE_COMPILE_MS + 60_000 });

test("a pill above the circle closes as the finger drags up, then confirms the lock for a second", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	const { x, y } = await voice.recordHolding();
	const hint = page.locator(LOCK_HINT);
	const lock = hint.locator("svg").first();
	const arrow = hint.locator("svg").last();
	const circle = await boxOf(voice.recorder);
	const open = await boxOf(hint);
	const lockAtRest = await boxOf(lock);

	expect(open.center.x).toBeCloseTo(circle.center.x, 0);
	expect(circle.y - open.bottom).toBeCloseTo(LOCK_HINT_GAP, 0);
	expect([open.width, open.height]).toEqual([32, 52]);
	expect(await opacityOf(arrow)).toBe(1);
	expect(
		await page.evaluate(
			([x, y, selector]) =>
				document.elementFromPoint(x, y)?.closest(selector) ?? null,
			[open.center.x, open.center.y, LOCK_HINT] as const,
		),
		"lets touches through",
	).toBeNull();

	await voice.fingers.move({
		1: { x, y: y - AXIS_SLOP_PX - LOCK_TRAVEL_PX / 2 },
	});
	await afterTwoFrames(page);
	const halfway = await boxOf(hint);
	expect(halfway.height).toBeCloseTo(42, 0);
	const risen = AXIS_SLOP_PX + LOCK_TRAVEL_PX / 2;
	expect(halfway.y).toBeCloseTo(open.y - risen, 0);
	expect((await boxOf(lock)).center.y).toBeCloseTo(
		lockAtRest.center.y - risen,
		0,
	);
	expect(await opacityOf(arrow)).toBe(0);

	await voice.fingers.move({ 1: { x, y: y - LOCK_DRAG_PX } });
	await voice.cancelButton.waitFor();
	const lockedAt = Date.now();
	await expect(hint).toHaveAttribute("data-state", "locked");
	await expect.poll(async () => (await boxOf(hint)).height).toBe(32);
	const locked = await boxOf(hint);
	expect(locked.width).toBe(32);
	expect(locked.y).toBeCloseTo(open.y - LOCK_DRAG_PX, 0);
	expect((await boxOf(lock)).center).toEqual({
		x: lockAtRest.center.x,
		y: lockAtRest.center.y - LOCK_DRAG_PX,
	});

	await expect(hint).toHaveCount(0);
	expect(Date.now() - lockedAt).toBeGreaterThan(500);
	await expect(voice.sendButton).toBeVisible();
	await voice.fingers.lift({ id: 1 });
});

test("the pill stays above the circle when the composer moves", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	await voice.recordHolding();

	await page.setViewportSize({ width: 360, height: 600 });

	await expect
		.poll(async () => {
			const circle = await boxOf(voice.recorder);
			const pill = await boxOf(page.locator(LOCK_HINT));
			return {
				aside: Math.round(pill.center.x - circle.center.x),
				gap: Math.round(circle.y - pill.bottom),
				moved: circle.bottom < 700,
			};
		})
		.toEqual({ aside: 0, gap: LOCK_HINT_GAP, moved: true });
	await voice.fingers.lift({ id: 1 });
});

test("the button that scrolls to the newest message steps aside for the pill", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	await page.locator(MESSAGE).last().hover();
	await page.mouse.wheel(0, -2000);
	const button = page.getByRole("button", {
		name: "Scroll to newest messages",
	});
	await button.waitFor();

	const { x, y } = await voice.recordHolding();
	await expect(button).toHaveCount(0);

	await voice.fingers.move({ 1: { x, y: y - LOCK_DRAG_PX } });
	await voice.cancelButton.waitFor();
	await expect(page.locator(LOCK_HINT)).toHaveCount(0);
	await expect(button).toBeVisible();
	await voice.fingers.lift({ id: 1 });
});

test("a pill on its way out comes back from where it was", async ({ page }) => {
	const voice = await VoiceComposer.open(page);
	const { x, y } = await voice.recordHolding();
	await voice.fingers.move({ 1: { x: x - AXIS_SLOP_PX - 1, y } });
	await page.waitForFunction(
		(selector) => {
			const pill = document.querySelector(selector);
			return pill && Number(getComputedStyle(pill).opacity) < 0.9;
		},
		LOCK_HINT,
		{ polling: "raf" },
	);

	const opacities = page.evaluate(
		(selector) =>
			new Promise<number[]>((resolve) => {
				const seen: number[] = [];
				const until = performance.now() + 600;
				const look = () => {
					const pill = document.querySelector(selector);
					seen.push(
						pill ? Number(getComputedStyle(pill).opacity) : 0,
					);
					if (performance.now() > until) resolve(seen);
					else requestAnimationFrame(look);
				};
				look();
			}),
		LOCK_HINT,
	);
	await voice.fingers.move({ 1: { x, y } });

	const seen = await opacities;
	const turn = seen.indexOf(Math.min(...seen));
	expect(seen[turn]).toBeGreaterThan(0);
	expect(rises(seen.slice(turn)), "returns steadily").toBe(true);
	expect(rises(seen.slice(0, turn + 1).reverse()), "left steadily").toBe(
		true,
	);
	expect(seen.at(-1)).toBe(1);
	await voice.fingers.lift({ id: 1 });
});

test("a tap, which starts locked, shows no pill", async ({ page }) => {
	const voice = await VoiceComposer.open(page);
	await page.evaluate((selector) => {
		const watched = window as unknown as { __pillSeen: boolean };
		watched.__pillSeen = false;
		new MutationObserver(() => {
			watched.__pillSeen ||= document.querySelector(selector) !== null;
		}).observe(document.body, { childList: true, subtree: true });
	}, LOCK_HINT);

	await voice.recordLocked();
	await afterTwoFrames(page);

	expect(
		await page.evaluate(
			() => (window as unknown as { __pillSeen: boolean }).__pillSeen,
		),
	).toBe(false);
});

test("going up, back down and then left cancels", async ({ page }) => {
	const voice = await VoiceComposer.open(page);
	const { x, y } = await voice.recordHolding();
	const origin = (await boxOf(voice.recorder)).center;
	const hint = page.locator(LOCK_HINT);

	for (const up of [30, 50, 40, 10])
		await voice.fingers.move({ 1: { x, y: y - up } });
	await afterTwoFrames(page);
	expect((await boxOf(hint)).height).toBe(52);
	await voice.fingers.move({ 1: { x: x - 60, y: y - 10 } });
	await expect(hint).toHaveCount(0);
	expect((await boxOf(voice.recorder)).center.x).toBeCloseTo(
		origin.x - 60 + AXIS_SLOP_PX,
		0,
	);

	await voice.fingers.move({ 1: { x: x - CANCEL_DRAG_PX, y: y - 10 } });
	await expect(voice.recorder).toHaveCount(0);
	expect(await voice.commands()).toContain("voice_cancel");
	expect(await voice.commands()).not.toContain("voice_finish");
	await voice.fingers.lift({ id: 1 });
});

test("the pill leaves while the finger slides to cancel and returns with it", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	const { x, y } = await voice.recordHolding();
	const hint = page.locator(LOCK_HINT);
	await expect(hint).toBeVisible();

	await voice.fingers.move({ 1: { x: x - AXIS_SLOP_PX - 1, y } });
	await expect(hint).toHaveCount(0);
	await voice.fingers.move({ 1: { x, y } });

	await expect(hint).toBeVisible();
	await voice.fingers.lift({ id: 1 });
	await expect(hint).toHaveCount(0);
});

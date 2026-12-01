import { expect, type Page, test } from "@playwright/test";

import { DEV_SERVER_URL } from "../playwright.config";
import {
	afterTwoFrames,
	captureInvokes,
	DEMO_CONVERSATION,
	FIRST_ROUTE_COMPILE_MS,
	watchRendered,
} from "./support/app";
import {
	backToInbox,
	MESSAGE,
	openConversation,
	row,
	rows,
	WIDE,
} from "./support/chat-stack";
import {
	expectEdgeSwipeArmed,
	progressEdgeSwipe,
	startEdgeSwipe,
	startEdgeSwipeUnarmed,
} from "./support/system-back";
import { restingToast } from "./support/toast";
import {
	boxOf,
	COMPOSER,
	RECORDED_MEDIA_ID,
	RECORDER,
	VoiceComposer,
} from "./support/voice-recorder";

test.use({ baseURL: DEV_SERVER_URL });
test.describe.configure({ timeout: FIRST_ROUTE_COMPILE_MS + 60_000 });

declare global {
	interface Window {
		__framesWithoutCircle: number;
	}
}

const STARTED = ["voice_cancel", "voice_start", "voice_begin"];
const SENT = [...STARTED, "voice_finish", "voice_upload"];
const DISCARDED = [...STARTED, "voice_cancel"];
const LOCK_DRAG_PX = 60;
const CANCEL_DRAG_PX = 200;
const AXIS_SLOP_PX = 20;
const PHONE = { width: 420, height: 800 };
const INTERRUPTED = "Recording was interrupted";
const RECORDING_TOAST = '[data-sonner-toast]:has-text("Recording")';

async function expectSent(voice: VoiceComposer): Promise<void> {
	await expect(voice.recorder).toHaveCount(0);
	await expect(voice.bar).toHaveCount(0);
	await expect.poll(() => voice.sentMessages()).toHaveLength(1);
	expect(await voice.sentMessages()).toEqual([
		expect.objectContaining({
			type: "Audio",
			body: { mediaId: RECORDED_MEDIA_ID },
		}),
	]);
	expect(await voice.commands()).toEqual(SENT);
}

async function expectDiscarded(voice: VoiceComposer): Promise<void> {
	await expect(voice.recorder).toHaveCount(0);
	await expect(voice.bar).toHaveCount(0);
	expect(await voice.commands()).toEqual(DISCARDED);
	expect(await voice.sentMessages()).toEqual([]);
}

test("a tap records locked until the circle is tapped", async ({ page }) => {
	const voice = await VoiceComposer.open(page);
	const haptics = await captureInvokes(page, "play_haptic");

	await voice.recordLocked();

	await expect(voice.sendButton).toBeVisible();
	await expect(voice.hint).toHaveCount(0);
	await expect(voice.stopwatch).toHaveText(/^\d:\d{2},\d$/);
	expect(await haptics()).toEqual([{ kind: "tap" }]);
	expect(await voice.commands()).toEqual(STARTED);

	await voice.press(voice.sendButton);
	await expectSent(voice);
	expect(await haptics()).toEqual([{ kind: "tap" }, { kind: "tap" }]);
});

test("Cancel discards a locked recording", async ({ page }) => {
	const voice = await VoiceComposer.open(page);
	const haptics = await captureInvokes(page, "play_haptic");
	await voice.recordLocked();

	await voice.press(voice.cancelButton);

	await expectDiscarded(voice);
	expect(await haptics()).toEqual([{ kind: "tap" }, { kind: "tap" }]);
});

test("a held microphone records until the finger lifts", async ({ page }) => {
	const voice = await VoiceComposer.open(page);
	const haptics = await captureInvokes(page, "play_haptic");

	await voice.recordHolding();

	await expect(voice.cancelButton).toHaveCount(0);
	await expect(voice.sendButton).toHaveCount(0);
	expect(await haptics()).toEqual([{ kind: "tap" }]);

	await voice.fingers.lift({ id: 1 });
	await expectSent(voice);
	expect(await haptics()).toEqual([{ kind: "tap" }, { kind: "tap" }]);
});

test("a tap that dismisses an inbox menu over the circle does not send", async ({
	page,
}) => {
	await page.setViewportSize(WIDE);
	const voice = await VoiceComposer.open(page, { platform: "macos" });
	await voice.recordLocked();
	const { center } = await boxOf(voice.recorder);
	await rows(page).nth(1).click({ button: "right" });
	const menu = page.getByRole("menu");
	await menu.waitFor();

	await page.mouse.click(center.x, center.y);

	await expect(menu).toHaveCount(0);
	expect(await voice.commands()).toEqual(STARTED);
	await expect
		.poll(() =>
			page.evaluate(() => getComputedStyle(document.body).pointerEvents),
		)
		.toBe("auto");
	await page.mouse.click(center.x, center.y);
	await expectSent(voice);
});

test("a message menu, which blurs the recording, ends it with a toast", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page, { platform: "macos" });
	await voice.recordLocked();

	await page.locator(MESSAGE).last().click({ button: "right" });

	await page.getByRole("menu").waitFor();
	await restingToast({ page, label: INTERRUPTED });
	await expectDiscarded(voice);
});

function framesWithoutCircle(page: Page): Promise<() => Promise<number>> {
	return page
		.evaluate(
			([recorder, composer]) => {
				window.__framesWithoutCircle = 0;
				const until = performance.now() + 1000;
				const fieldShows = () =>
					[...document.querySelectorAll(`${composer} textarea`)].some(
						(field) => {
							let opacity = 1;
							for (
								let layer: Element | null = field;
								layer !== null;
								layer = layer.parentElement
							)
								opacity *= Number(
									getComputedStyle(layer).opacity,
								);
							return opacity > 0;
						},
					);
				const look = (now: number) => {
					if (
						document.querySelector(recorder) === null ||
						fieldShows()
					)
						window.__framesWithoutCircle++;
					if (now < until) requestAnimationFrame(look);
				};
				requestAnimationFrame(look);
			},
			[RECORDER, COMPOSER] as const,
		)
		.then(() => () => page.evaluate(() => window.__framesWithoutCircle));
}

for (const { change, from, to } of [
	{ change: "widening", from: PHONE, to: WIDE },
	{ change: "narrowing", from: WIDE, to: PHONE },
])
	for (const how of ["locked", "held", "full"] as const)
		test(`${change} the window past the split keeps a ${how} recording`, async ({
			page,
		}) => {
			await page.setViewportSize(from);
			const voice = await VoiceComposer.open(page);
			const haptics = await captureInvokes(page, "play_haptic");
			if (how === "held") await voice.recordHolding();
			else await voice.recordLocked();
			if (how === "full") await voice.emit({ type: "limit" });
			const before = await voice.stopwatch.textContent();
			const gaps = await framesWithoutCircle(page);

			await page.setViewportSize(to);

			await expect(voice.cancelButton).toBeVisible();
			await expect(voice.hint).toHaveCount(0);
			if (how === "held") await voice.fingers.lift({ id: 1 });
			await page.waitForTimeout(1000);
			expect(await gaps()).toBe(0);
			const circle = await boxOf(voice.recorder);
			const icon = await boxOf(voice.microphone.locator("svg"));
			expect(circle.center.x).toBeCloseTo(icon.center.x, 0);
			expect(circle.center.y).toBeCloseTo(icon.center.y, 0);
			if (how === "full")
				await expect(voice.stopwatch).toHaveText("1:05,0");
			else expect(await voice.stopwatch.textContent()).not.toBe(before);
			expect(await voice.commands()).toEqual(STARTED);
			expect(await page.locator(RECORDING_TOAST).count()).toBe(0);
			expect(await haptics()).toHaveLength(how === "held" ? 2 : 1);

			await voice.press(voice.sendButton);
			await expectSent(voice);
		});

test("a finger that dragged up to lock does nothing more while another finger sends", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	const haptics = await captureInvokes(page, "play_haptic");
	const { x, y } = await voice.recordHolding();

	await voice.fingers.move({ 1: { x, y: y + 60 } });
	await voice.fingers.move({ 1: { x, y: y - LOCK_DRAG_PX + 1 } });
	await afterTwoFrames(page);
	await expect(voice.hint).toBeVisible();
	await expect(voice.cancelButton).toHaveCount(0);

	await voice.fingers.move({ 1: { x, y: y - LOCK_DRAG_PX } });
	await voice.cancelButton.waitFor();
	expect(await haptics()).toHaveLength(2);
	const locked = await boxOf(voice.recorder);

	await voice.fingers.move({ 1: { x: x - CANCEL_DRAG_PX, y } });
	await voice.fingers.move({ 1: locked.center });
	await afterTwoFrames(page);
	expect(await boxOf(voice.recorder)).toEqual(locked);
	expect(await voice.commands()).toEqual(STARTED);

	await voice.press(voice.sendButton, { id: 2 });
	await expectSent(voice);
	await voice.fingers.lift({ id: 1 });
	await afterTwoFrames(page);
	expect(await voice.commands()).toEqual(SENT);
});

test("lifting the finger that locked keeps recording", async ({ page }) => {
	const voice = await VoiceComposer.open(page);
	const { x, y } = await voice.recordHolding();
	await voice.fingers.move({ 1: { x, y: y - LOCK_DRAG_PX } });
	await voice.cancelButton.waitFor();

	await voice.fingers.move({ 1: (await boxOf(voice.recorder)).center });
	await voice.fingers.lift({ id: 1 });
	await afterTwoFrames(page);

	expect(await voice.commands()).toEqual(STARTED);
	await voice.press(voice.sendButton);
	await expectSent(voice);
});

test("a drag released 1px before the cancel distance sends", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	const { x, y } = await voice.recordHolding();
	await voice.fingers.move({ 1: { x: x - 30, y } });
	await voice.fingers.move({ 1: { x: x - CANCEL_DRAG_PX + 1, y } });

	await voice.fingers.lift({ id: 1 });

	await expectSent(voice);
});

test("a drag that reaches the cancel distance discards while still held", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	const { x, y } = await voice.recordHolding();
	const microphone = await boxOf(voice.microphone);
	const haptics = await captureInvokes(page, "play_haptic");
	await voice.fingers.move({ 1: { x: x - 30, y } });

	await voice.fingers.move({ 1: { x: x - CANCEL_DRAG_PX, y } });

	await expectDiscarded(voice);
	expect(await haptics()).toEqual([{ kind: "tap" }]);
	expect(await boxOf(voice.microphone)).toEqual(microphone);
	await voice.fingers.move({ 1: { x, y } });
	await voice.fingers.lift({ id: 1 });
	await afterTwoFrames(page);
	expect(await voice.commands()).toEqual(DISCARDED);
});

test("a right-to-left layout cancels toward the right edge only", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page, {
		path: `${DEMO_CONVERSATION}?locale=ar-XB`,
	});
	const { x, y } = await voice.recordHolding();
	const { center } = await boxOf(voice.recorder);

	await voice.fingers.move({ 1: { x: 0, y } });
	await afterTwoFrames(page);
	expect((await boxOf(voice.recorder)).center).toEqual(center);

	await voice.fingers.move({ 1: { x: x + 100, y } });
	await afterTwoFrames(page);
	expect((await boxOf(voice.recorder)).center.x).toBeCloseTo(
		center.x + 100 - AXIS_SLOP_PX,
		0,
	);
	await voice.fingers.move({ 1: { x: x + CANCEL_DRAG_PX, y } });
	await expectDiscarded(voice);
	await voice.fingers.lift({ id: 1 });
});

test("a blocked microphone permission explains itself without any recording UI", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page, {
		refusal: "permissionBlocked",
	});
	const everRecorded = await watchRendered(page, { selector: RECORDER });

	await voice.press(voice.microphone);

	await restingToast({ page, label: "Microphone permission denied" });
	expect(await everRecorded()).toBe(false);
	await expect(voice.bar).toHaveCount(0);
	expect(await voice.commands()).toEqual(["voice_cancel", "voice_start"]);
});

test("losing the microphone ends the recording with a toast", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	await voice.recordLocked();

	await voice.emit({ type: "ended", reason: "deviceLost" });

	await restingToast({
		page,
		label: "Recording stopped because the microphone was disconnected",
	});
	await expect(voice.recorder).toHaveCount(0);
	await expect(voice.bar).toHaveCount(0);
	await expect(voice.microphone).toBeVisible();
	expect(await voice.sentMessages()).toEqual([]);
});

test("the recorder answers pings", async ({ page }) => {
	const voice = await VoiceComposer.open(page);
	await voice.recordLocked();

	await voice.emit({ type: "ping" });

	await expect
		.poll(() => voice.calls())
		.toContainEqual(
			expect.objectContaining({ command: "voice_pong", showing: true }),
		);
});

for (const { how, record } of [
	{ how: "locked", record: (voice: VoiceComposer) => voice.recordLocked() },
	{ how: "held", record: (voice: VoiceComposer) => voice.recordHolding() },
])
	test(`a ${how} recording waits at the limit until it is sent`, async ({
		page,
	}) => {
		const voice = await VoiceComposer.open(page);
		await record(voice);

		await voice.emit({ type: "limit" });

		await expect(voice.stopwatch).toHaveText("1:05,0");
		await expect(voice.cancelButton).toBeVisible();
		await expect(voice.sendButton).toBeVisible();
		if (how === "held") await voice.fingers.lift({ id: 1 });
		await page.waitForTimeout(1500);
		await expect(voice.stopwatch).toHaveText("1:05,0");
		expect(await voice.sentMessages()).toEqual([]);

		await voice.press(voice.sendButton);

		await expectSent(voice);
	});

test("a full recording is discarded by Cancel", async ({ page }) => {
	const voice = await VoiceComposer.open(page);
	await voice.recordLocked();
	await voice.emit({ type: "limit" });
	await expect(voice.stopwatch).toHaveText("1:05,0");

	await voice.press(voice.cancelButton);

	await expectDiscarded(voice);
});

test("leaving the conversation discards the recording", async ({ page }) => {
	const voice = await VoiceComposer.open(page);
	await voice.recordLocked();

	await voice.press(backToInbox(page));

	await expect(page).toHaveURL(/\/chat$/);
	await expectDiscarded(voice);
	expect(await page.locator(RECORDING_TOAST).count()).toBe(0);
});

test("a click on the open conversation in the inbox keeps recording", async ({
	page,
}) => {
	await page.setViewportSize(WIDE);
	const voice = await VoiceComposer.open(page, { platform: "macos" });
	await voice.recordLocked();

	await row(page, { href: DEMO_CONVERSATION }).click();
	await afterTwoFrames(page);

	expect(await voice.commands()).toEqual(STARTED);
	await voice.press(voice.sendButton);
	await expectSent(voice);
});

test("an iOS back swipe cannot begin while the microphone is opening", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page, { platform: "ios" });
	await backToInbox(page).click();
	await rows(page).nth(1).waitFor();
	await openConversation(page, { href: DEMO_CONVERSATION });
	await voice.ready();
	await expectEdgeSwipeArmed(page, { armed: true });
	await voice.keepOpening();

	await voice.press(voice.microphone);
	await afterTwoFrames(page);

	expect(await voice.commands()).toEqual(["voice_cancel", "voice_start"]);
	expect(await startEdgeSwipeUnarmed(page)).toBe(false);
	await voice.finishOpening();
	await voice.cancelButton.waitFor();
	expect(await startEdgeSwipeUnarmed(page)).toBe(false);

	await voice.press(voice.cancelButton);
	await expect(voice.bar).toHaveCount(0);
	expect(await startEdgeSwipeUnarmed(page)).toBe(true);
});

test("the microphone starts nothing while an iOS back swipe is under way", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page, { platform: "ios" });
	await backToInbox(page).click();
	await rows(page).nth(1).waitFor();
	await openConversation(page, { href: DEMO_CONVERSATION });
	await voice.ready();
	await expectEdgeSwipeArmed(page, { armed: true });
	expect(await startEdgeSwipe(page)).toBe(true);
	await progressEdgeSwipe(page, 0.02);

	await voice.press(voice.microphone);
	await afterTwoFrames(page);

	expect(await voice.commands()).toEqual(["voice_cancel"]);
});

for (const keyboard of ["up", "down"] as const)
	for (const focused of [true, false])
		for (const end of ["send", "cancel"] as const)
			test(`${end} with the Android keyboard ${keyboard} and the field ${focused ? "focused" : "left"} raises no keyboard`, async ({
				page,
			}) => {
				await page.addInitScript(() => {
					window.__AndroidInsets = {
						top: () => 0,
						bottom: () => 0,
						left: () => 0,
						right: () => 0,
						imeVisible: () => true,
					};
				});
				const voice = await VoiceComposer.open(page);
				const field = page.locator(`${COMPOSER} textarea`);
				if (focused) await field.focus();
				await voice.recordLocked();
				await page.evaluate((shown) => {
					window.__AndroidInsets!.imeVisible = () => shown;
				}, keyboard === "up");
				const clicked = await page.evaluateHandle(() => {
					const seen: string[] = [];
					addEventListener("click", ({ target }) =>
						seen.push((target as Element).tagName),
					);
					return seen;
				});

				await voice.press(
					end === "send" ? voice.sendButton : voice.cancelButton,
				);
				await expect(voice.bar).toHaveCount(0);
				await afterTwoFrames(page);

				if (focused && keyboard === "up")
					await expect(field).toBeFocused();
				else await expect(field).not.toBeFocused();
				expect(await clicked.jsonValue()).toEqual([]);
			});

test("a tap on the edge of the circle presses nothing behind it", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	await voice.recordLocked();
	const { x, center } = await boxOf(voice.recorder);

	const landing = voice.fingers.down({ id: 1, x: x + 5, y: center.y });
	await Promise.all([landing, voice.fingers.lift({ id: 1 })]);

	await expectSent(voice);
	await afterTwoFrames(page);
	await expect(page.getByRole("dialog")).toHaveCount(0);
});

test("a recording that ended out of sight is explained once the page is back", async ({
	page,
}) => {
	const voice = await VoiceComposer.open(page);
	await voice.recordLocked();
	const becomes = (state: DocumentVisibilityState) =>
		page.evaluate((state) => {
			Object.defineProperty(document, "visibilityState", {
				value: state,
				configurable: true,
			});
			document.dispatchEvent(new Event("visibilitychange"));
		}, state);

	await becomes("hidden");
	await voice.emit({ type: "ended", reason: "hidden" });
	await expect(voice.bar).toHaveCount(0);
	await afterTwoFrames(page);
	expect(await page.locator(RECORDING_TOAST).count()).toBe(0);
	await becomes("visible");

	await restingToast({
		page,
		label: "Recording stopped because Open Grind left the screen",
	});
});

test("a reloaded page drops whatever was still recording", async ({ page }) => {
	const voice = await VoiceComposer.open(page);
	await voice.recordLocked();

	await page.reload();
	await voice.ready();

	expect(await voice.calls()).toEqual([
		{ command: "voice_cancel", attempt: null },
	]);
	await expect(voice.recorder).toHaveCount(0);
});

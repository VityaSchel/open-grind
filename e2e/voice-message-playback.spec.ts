import { expect, type Locator, type Page, test } from "@playwright/test";

import { DEV_SERVER_URL } from "../playwright.config";
import {
	afterTwoFrames,
	FIRST_ROUTE_COMPILE_MS,
	INCOMING_ROW,
	TrustedTouch,
} from "./support/app";
import { backToInbox, openConversation } from "./support/chat-stack";
import { boxOf, VoiceComposer } from "./support/voice-recorder";

test.use({ baseURL: DEV_SERVER_URL });
test.describe.configure({ timeout: FIRST_ROUTE_COMPILE_MS + 60_000 });

declare global {
	interface Window {
		__voiceAudio: HTMLAudioElement[];
	}
}

const CHAT = "/chat/100250:123456000";
const VOICE = '[data-slot="voice-message"]';
const BUBBLE = '[data-slot="message-bubble"]';
const PLAY_FAILED = "Couldn’t play voice message";
const TO_THE_END_MS = 20_000;
const ALL_SOLID = /^█+$/;
const PLAYED_THEN_DIM = /^█+░+$/;

type AudioState = { paused: boolean; seconds: number };

class VoiceBubble {
	readonly play: Locator;
	readonly waveform: Locator;

	constructor(readonly root: Locator) {
		this.play = root.locator('[data-slot="voice-message-play"]');
		this.waveform = root.locator('[data-slot="voice-message-waveform"]');
	}

	async second(): Promise<number> {
		return Number(await this.waveform.getAttribute("aria-valuenow"));
	}

	shades(): Promise<string> {
		return this.waveform.locator("span").evaluateAll((bars) =>
			bars
				.map((bar) => {
					const channels =
						getComputedStyle(bar).backgroundColor.match(/[\d.]+/g);
					return Number(channels?.[3] ?? 1) > 0.99 ? "█" : "░";
				})
				.join(""),
		);
	}

	heights(): Promise<number[]> {
		return this.waveform
			.locator("span")
			.evaluateAll((bars) =>
				bars.map((bar) => bar.getBoundingClientRect().height),
			);
	}

	async pointAt(share: number): Promise<{ x: number; y: number }> {
		const { x, width, center } = await boxOf(this.waveform);
		return { x: x + width * share, y: center.y };
	}

	async loaded(): Promise<void> {
		await this.root.scrollIntoViewIfNeeded();
		await expect.poll(() => this.shades()).toMatch(ALL_SOLID);
	}
}

async function watchVoiceAudio(
	page: Page,
): Promise<() => Promise<AudioState[]>> {
	await page.addInitScript(() => {
		window.__voiceAudio = [];
		const NativeAudio = window.Audio;
		window.Audio = class extends NativeAudio {
			constructor(src?: string) {
				super(src);
				window.__voiceAudio.push(this);
			}
		};
	});
	return () =>
		page.evaluate(() =>
			window.__voiceAudio.map((audio) => ({
				paused: audio.paused,
				seconds: audio.currentTime,
			})),
		);
}

async function openVoiceChat(page: Page) {
	const audio = await watchVoiceAudio(page);
	const voice = await VoiceComposer.open(page, { path: CHAT });
	const bubbles = page.locator(VOICE);
	await expect(bubbles).toHaveCount(2);
	return {
		voice,
		audio,
		received: new VoiceBubble(bubbles.first()),
		sent: new VoiceBubble(bubbles.nth(1)),
	};
}

function receivedRow(page: Page): Locator {
	return page.locator(INCOMING_ROW).filter({ has: page.locator(VOICE) });
}

async function expectNoPlaybackFailure(page: Page): Promise<void> {
	await afterTwoFrames(page);
	await expect(
		page.locator("[data-sonner-toast]", { hasText: PLAY_FAILED }),
	).toHaveCount(0);
}

test("both voice messages show their lengths over solid waveforms at rest", async ({
	page,
}) => {
	const { received, sent } = await openVoiceChat(page);

	await expect(received.root).toHaveText("0:07");
	await expect(sent.root).toHaveText("0:21");
	for (const bubble of [received, sent]) {
		await bubble.loaded();
		await expect(bubble.root).toHaveAttribute("data-state", "rest");
		await expect(bubble.play).toBeEnabled();
		await expect(bubble.play).toHaveAccessibleName("Play voice message");
		expect(new Set(await bubble.heights()).size).toBeGreaterThan(1);
	}
	expect((await boxOf(sent.root)).width).toBeGreaterThan(
		(await boxOf(received.root)).width,
	);
});

test.describe("with a mouse on macOS", () => {
	test.use({ hasTouch: false });

	test("the play button and the time stay out of text selection while the rest of the bubble can be selected", async ({
		page,
	}) => {
		await VoiceComposer.open(page, { path: CHAT, platform: "macos" });
		const voice = page.locator(VOICE).first();
		await voice.waitFor();

		const selectable = await voice.evaluate((root) =>
			[
				root.closest('[data-slot="message-bubble"]'),
				root.querySelector('[data-slot="voice-message-play"]'),
				root.querySelector('[data-slot="voice-message-play"] svg'),
				root.querySelector(".tabular-nums"),
			].map((part) => part && getComputedStyle(part).userSelect),
		);

		expect(selectable).toEqual(["text", "none", "none", "none"]);
	});
});

test("playing counts up over dimmed bars, a pause holds the spot, and the end returns to rest", async ({
	page,
}) => {
	const { received, audio } = await openVoiceChat(page);
	await received.loaded();

	await received.play.click();

	await expect(received.root).toHaveAttribute("data-state", "playing");
	await expect(received.play).toHaveAccessibleName("Pause voice message");
	await expect.poll(() => received.second()).toBeGreaterThanOrEqual(1);
	await expect(received.root).toHaveText(/^\s*0:0[1-7]\s*$/);
	await expect.poll(() => received.shades()).toMatch(PLAYED_THEN_DIM);

	await received.play.click();

	await expect(received.root).toHaveAttribute("data-state", "paused");
	await expect(received.play).toHaveAccessibleName("Play voice message");
	const held = {
		text: await received.root.textContent(),
		shades: await received.shades(),
		audio: await audio(),
	};
	expect(held.shades).toMatch(PLAYED_THEN_DIM);
	expect(held.audio).toEqual([
		{ paused: true, seconds: expect.any(Number) as unknown as number },
	]);
	await page.waitForTimeout(400);
	expect(await received.root.textContent()).toBe(held.text);
	expect(await received.shades()).toBe(held.shades);
	expect(await audio()).toEqual(held.audio);

	await received.play.click();

	await expect(received.root).toHaveAttribute("data-state", "playing");
	const [resumed] = await audio();
	expect(resumed!.seconds).toBeGreaterThanOrEqual(held.audio[0]!.seconds);
	await expect(received.root).toHaveAttribute("data-state", "rest", {
		timeout: TO_THE_END_MS,
	});
	await expect(received.root).toHaveText("0:07");
	await expect(received.play).toHaveAccessibleName("Play voice message");
	expect(await received.shades()).toMatch(ALL_SOLID);
	await expectNoPlaybackFailure(page);
});

test("starting another voice message returns the first one to rest", async ({
	page,
}) => {
	const { received, sent, audio } = await openVoiceChat(page);
	await received.play.click();
	await expect.poll(() => received.second()).toBeGreaterThanOrEqual(1);

	await sent.play.click();

	await expect(sent.root).toHaveAttribute("data-state", "playing");
	await expect(received.root).toHaveAttribute("data-state", "rest");
	await expect(received.root).toHaveText("0:07");
	await expect(received.play).toHaveAccessibleName("Play voice message");
	await expect.poll(() => received.shades()).toMatch(ALL_SOLID);
	await expect.poll(() => sent.second()).toBeGreaterThanOrEqual(1);
	expect((await audio()).filter(({ paused }) => !paused)).toHaveLength(1);
	await expectNoPlaybackFailure(page);
});

test("the arrow keys reach the waveform through the message list and seek without leaving it", async ({
	page,
}) => {
	const { received } = await openVoiceChat(page);
	await received.loaded();
	await received.play.focus();

	await page.keyboard.press("ArrowRight");
	await expect(received.waveform).toBeFocused();

	await page.keyboard.press("ArrowRight");
	await expect(received.root).toHaveAttribute("data-state", "paused");
	await expect(received.waveform).toHaveAttribute("aria-valuenow", "1");
	await page.keyboard.press("End");
	await expect(received.waveform).toHaveAttribute("aria-valuenow", "7");
	await page.keyboard.press("Home");
	await expect(received.waveform).toHaveAttribute("aria-valuenow", "0");
	await expect(received.waveform).toBeFocused();
});

test("a click on a resting waveform pauses the message at that spot", async ({
	page,
}) => {
	const { received, sent, audio } = await openVoiceChat(page);
	await sent.loaded();
	const middle = await sent.pointAt(0.5);

	await page.mouse.click(middle.x, middle.y);

	await expect(sent.root).toHaveAttribute("data-state", "paused");
	await expect(sent.root).toHaveText("0:10");
	await expect(sent.waveform).toHaveAttribute("aria-valuenow", "10");
	const shades = await sent.shades();
	expect(shades).toMatch(PLAYED_THEN_DIM);
	expect(shades.indexOf("░") / shades.length).toBeCloseTo(0.5, 1);
	await expect(received.root).toHaveAttribute("data-state", "rest");
	expect(await audio()).toEqual([]);

	await sent.play.click();

	await expect(sent.root).toHaveAttribute("data-state", "playing");
	expect(await sent.second()).toBeGreaterThanOrEqual(10);
	await expect.poll(() => sent.second()).toBeGreaterThanOrEqual(11);
	await expectNoPlaybackFailure(page);
});

test("a mouse drag across the waveform scrubs without starting a swipe reply", async ({
	page,
}) => {
	const { received } = await openVoiceChat(page);
	await received.loaded();
	const row = receivedRow(page);
	const rest = await boxOf(row);
	const start = await received.pointAt(0.2);
	const middle = await received.pointAt(0.5);
	const late = await received.pointAt(0.8);

	await page.mouse.move(start.x, start.y);
	await page.mouse.down();
	await expect(received.root).toHaveAttribute("data-state", "paused");
	await expect(received.root).toHaveText("0:01");
	await page.mouse.move(middle.x, middle.y, { steps: 8 });
	await expect(received.root).toHaveText("0:03");
	await page.mouse.move(late.x, late.y, { steps: 8 });
	await expect(received.root).toHaveText("0:05");
	expect(await boxOf(row)).toEqual(rest);
	await page.mouse.move(rest.right + 40, late.y, { steps: 8 });
	await expect(received.root).toHaveText("0:07");
	await page.mouse.up();
	await afterTwoFrames(page);

	await expect(page.getByLabel("Cancel reply")).toHaveCount(0);
	await expect(received.root).toHaveAttribute("data-state", "paused");
	await expect(received.root).toHaveText("0:07");
	expect(await boxOf(row)).toEqual(rest);
});

test("a sideways touch drag across the waveform scrubs without starting a swipe reply", async ({
	page,
}) => {
	const { received } = await openVoiceChat(page);
	await received.loaded();
	const row = receivedRow(page);
	const rest = await boxOf(row);
	const touch = await TrustedTouch.attach(page);

	await touch.drag(
		page,
		await received.pointAt(0.1),
		await received.pointAt(0.9),
		{ steps: 14, holdMs: 16, release: false },
	);

	await expect(received.root).toHaveAttribute("data-state", "paused");
	await expect(received.root).toHaveText("0:06");
	expect(await boxOf(row)).toEqual(rest);
	await touch.end();
	await afterTwoFrames(page);
	await expect(page.getByLabel("Cancel reply")).toHaveCount(0);
	await expect(received.root).toHaveText("0:06");

	const bubble = await boxOf(row.locator(BUBBLE));
	const belowVoice =
		(bubble.bottom + (await boxOf(received.root)).bottom) / 2;
	await touch.drag(
		page,
		{ ...(await received.pointAt(0.1)), y: belowVoice },
		{ ...(await received.pointAt(0.9)), y: belowVoice },
		{ steps: 14, holdMs: 16 },
	);
	await expect(page.getByLabel("Cancel reply")).toBeVisible();
	await expect(received.root).toHaveText("0:06");
});

test("recording a voice message pauses the one playing and disables every play button until it ends", async ({
	page,
}) => {
	const { voice, received, sent, audio } = await openVoiceChat(page);
	await sent.play.click();
	await expect.poll(() => sent.second()).toBeGreaterThanOrEqual(1);

	await voice.recordLocked();

	await expect(sent.root).toHaveAttribute("data-state", "paused");
	await expect(received.play).toBeDisabled();
	await expect(sent.play).toBeDisabled();
	await expect
		.poll(async () => (await audio()).map(({ paused }) => paused))
		.toEqual([true]);
	const held = await sent.root.textContent();

	await voice.press(voice.cancelButton);

	await expect(voice.bar).toHaveCount(0);
	await expect(received.play).toBeEnabled();
	await expect(sent.play).toBeEnabled();
	await expect(sent.root).toHaveAttribute("data-state", "paused");
	await expect(sent.root).toHaveText(held!);
});

test("leaving the chat stops the voice message and it reopens at rest", async ({
	page,
}) => {
	const { voice, sent, audio } = await openVoiceChat(page);
	await sent.play.click();
	await expect.poll(() => sent.second()).toBeGreaterThanOrEqual(1);

	await voice.press(backToInbox(page));

	await expect(page).toHaveURL(/\/chat$/);
	await expect
		.poll(async () => (await audio()).map(({ paused }) => paused))
		.toEqual([true]);
	await openConversation(page, { href: CHAT });
	const reopened = new VoiceBubble(page.locator(VOICE).nth(1));
	await expect(reopened.root).toHaveAttribute("data-state", "rest");
	await expect(reopened.root).toHaveText("0:21");
	await expectNoPlaybackFailure(page);
});

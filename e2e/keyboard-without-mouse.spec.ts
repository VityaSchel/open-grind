import { expect, type Locator, type Page, test } from "@playwright/test";

import { DEV_SERVER_URL } from "../playwright.config";
import {
	emitMessageSent,
	FIRST_ROUTE_COMPILE_MS,
	installEventInjection,
	installTauriShim,
} from "./support/app";
import { CHAT_MEDIA_HOST, serveImages } from "./support/media";
import { UPDATE_TOASTS_MODULE_URL } from "./support/toast";

const TOASTS = "Alt+KeyT";
const MESSAGE_TOAST_LIFE_MS = 4000;
const MESSAGE_TOAST = ".incoming-message-toast";
const UPDATE_TOAST = ".update-toast";
const ALBUM_CHAT = "/chat/100006:123456000";

test.use({ baseURL: DEV_SERVER_URL, hasTouch: false });
test.describe.configure({ timeout: 180_000 });

const scrollTop = (scroller: Locator) =>
	scroller.evaluate((element) => Math.round(element.scrollTop));

async function open(
	page: Page,
	{ path, ready }: { path: string; ready: string },
): Promise<Locator> {
	await installTauriShim(page, { platform: "macos" });
	await installEventInjection(page);
	await page.goto(path);
	const shown = page.locator(ready).first();
	await shown.waitFor({ timeout: FIRST_ROUTE_COMPILE_MS });
	await expect(page.locator("body")).toBeFocused();
	return shown;
}

test.describe("a screen that was just opened", () => {
	test("scrolls with the page, line and end keys before anything has focus", async ({
		page,
	}) => {
		await open(page, {
			path: "/settings/app/credits",
			ready: '[data-slot="credit-row"]',
		});
		const scroller = page.locator('[data-slot="subpage-scroller"]');

		await page.keyboard.press("PageDown");
		await expect.poll(() => scrollTop(scroller)).toBeGreaterThan(300);

		await page.keyboard.press("Home");
		await expect.poll(() => scrollTop(scroller)).toBe(0);

		await page.keyboard.press("ArrowDown");
		await expect.poll(() => scrollTop(scroller)).toBe(40);
	});

	test("offers Refresh when Up is pressed at its top", async ({ page }) => {
		await open(page, {
			path: "/chat",
			ready: '[data-slot="conversation-row"] a',
		});
		const refresh = page.getByRole("button", { name: "Refresh" });
		await expect(refresh).toHaveCount(0);

		await page.keyboard.press("ArrowUp");

		await expect(refresh).toBeVisible();
	});

	test("scrolls while focus rests on the bar below it", async ({ page }) => {
		await open(page, {
			path: "/chat",
			ready: '[data-slot="conversation-row"] a',
		});
		const scroller = page.locator('[data-slot="conversations-scroller"]');
		await page.getByRole("link", { name: "Browse" }).focus();

		await page.keyboard.press("PageDown");

		await expect.poll(() => scrollTop(scroller)).toBeGreaterThan(0);
		await expect(page.getByRole("link", { name: "Browse" })).toBeFocused();
	});
});

test.describe("a toast", () => {
	async function settingsWithFocus(page: Page): Promise<Locator> {
		await open(page, {
			path: "/chat",
			ready: '[data-slot="conversation-row"]',
		});
		await page.getByRole("link", { name: "Me", exact: true }).click();
		const link = page.getByRole("link", { name: "App settings" });
		await link.focus();
		return link;
	}

	async function deliverMessage(page: Page): Promise<Locator> {
		await emitMessageSent(page, {
			type: "Text",
			body: { text: "Hold still" },
			messageId: "held",
			conversationId: "100009:123456000",
			senderId: 100009,
			timestamp: Date.now() + 60_000,
			unsent: false,
			reactions: [],
			replyToMessage: null,
		});
		const toast = page.locator(MESSAGE_TOAST);
		await expect(toast).toBeVisible();
		return toast;
	}

	test("stays while it has keyboard focus and leaves once focus moves on", async ({
		page,
	}) => {
		await settingsWithFocus(page);
		const toast = await deliverMessage(page);

		await page.keyboard.press(TOASTS);
		await page.keyboard.press("Tab");
		await page.waitForTimeout(MESSAGE_TOAST_LIFE_MS * 1.5);
		expect(await toast.count()).toBe(1);

		await page.getByRole("link", { name: "App settings" }).focus();
		await expect(toast).toHaveCount(0);
	});

	test("that offers an update closes from the keyboard and hands focus back", async ({
		page,
	}) => {
		const before = await settingsWithFocus(page);
		await page.evaluate(async (module) => {
			const { showStage } = await import(module);
			showStage({
				view: { stage: "available", received: 0, total: 0 },
				kind: "update",
				onActivate: () => {},
				onCancel: () => {},
				onDismiss: () => {},
			});
		}, UPDATE_TOASTS_MODULE_URL);
		const toast = page.locator(UPDATE_TOAST);
		const close = toast.getByRole("button", { name: "Close notification" });
		await expect(toast).toBeVisible();
		await expect(close).toHaveCSS("clip-path", "inset(50%)");

		await page.keyboard.press(TOASTS);
		for (let stop = 0; stop < 3; stop++) await page.keyboard.press("Tab");
		await expect(close).toBeFocused();
		await expect(close).toHaveCSS("clip-path", "none");
		await page.keyboard.press("Enter");

		await expect(toast).toHaveCount(0);
		await expect(before).toBeFocused();
	});
});

test("a zoomed photo in an album pans sideways before the next photo shows", async ({
	page,
}) => {
	await serveImages(page, CHAT_MEDIA_HOST);
	await open(page, { path: ALBUM_CHAT, ready: '[data-slot="message"]' });
	const album = page.getByRole("button", { name: "Open album" }).last();
	await album.focus();
	await page.keyboard.press("Enter");
	const position = (shown: string) => page.getByText(shown, { exact: true });
	await expect(position("1 / 3")).toBeVisible();
	await page.waitForFunction(
		() =>
			(window as { pswp?: { opener: { isOpen: boolean } } }).pswp?.opener
				.isOpen === true,
	);
	const zoomed = page.locator(".pswp--zoomed-in");

	await page.keyboard.press("z");
	await expect(zoomed).toBeVisible();
	const photo = page.locator(
		'.pswp__item:not([aria-hidden="true"]) .pswp__zoom-wrap',
	);
	const left = async () => (await photo.boundingBox())?.x ?? Number.NaN;
	await page.waitForTimeout(500);
	const start = await left();

	await page.keyboard.press("ArrowRight");
	await expect.poll(left).toBeLessThan(start);
	await expect(position("1 / 3")).toBeVisible();

	await page.keyboard.press("z");
	await expect(zoomed).toHaveCount(0);
	await page.keyboard.press("ArrowRight");
	await expect(position("2 / 3")).toBeVisible();
});

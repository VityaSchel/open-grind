import { expect, type Page, test } from "@playwright/test";

import { MEDIA_SLOT_CELL as CELL } from "./support/albums";
import { FIRST_ROUTE_COMPILE_MS, installTauriShim } from "./support/app";
import { CHAT_MEDIA_HOST, serveImages } from "./support/media";

const STATUS = '[data-slot="media-slot-grid-status"]';

test.use({ viewport: { width: 412, height: 860 }, hasTouch: true });

const mediaOrder = (page: Page) =>
	page
		.locator(`${CELL} img`)
		.evaluateAll((images) =>
			images.map((image) => image.getAttribute("src") ?? ""),
		);

async function openProfileEditor(page: Page): Promise<void> {
	await installTauriShim(page, { platform: "android" });
	await page.addInitScript(() => {
		window.__AndroidTalkBack = { running: () => true };
	});
	await serveImages(page, CHAT_MEDIA_HOST);
	await page.goto("/settings/profile");
	await page
		.locator(CELL)
		.first()
		.waitFor({ timeout: FIRST_ROUTE_COMPILE_MS });
}

// TalkBack's double tap focuses the element and then presses it as a mouse would.
async function doubleTap(page: Page, name: string): Promise<void> {
	const button = page.getByRole("button", { name });
	await button.focus();
	await button.click();
}

test("TalkBack moves a profile photo with two taps", async ({ page }) => {
	await openProfileEditor(page);
	const [first, second] = await mediaOrder(page);

	await doubleTap(page, "Move: Profile photo in slot 1");
	await expect(page.locator(STATUS)).toHaveText(/^\s*Picked up at 1 of 2/);

	await doubleTap(page, "Place at 2 of 2");
	await expect(page.locator(STATUS)).toHaveText(/^\s*Dropped at 2 of 2/);
	expect(await mediaOrder(page)).toEqual([second, first]);
	await expect(page.locator(CELL).nth(1)).toBeFocused();
});

test("the move button leaves the remove button reachable", async ({ page }) => {
	await openProfileEditor(page);

	await page
		.getByRole("button", { name: "Remove profile photo in slot 1" })
		.click();

	await expect(
		page.getByRole("button", { name: "Keep profile photo in slot 1" }),
	).toBeVisible();
});

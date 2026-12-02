import { expect, type Page, test } from "@playwright/test";

import {
	hoverPen,
	installTauriShim,
	MESSAGE_ROW,
	TrustedTouch,
} from "./support/app";

const CONVERSATION = "/chat/100001:123456000";
const REACTABLE = "Sed do eiusmod tempor incididunt?";
const REACT_BUTTON = { name: "React with fire" };
const HINT = "Double tap to";
const CHIP = 'img[alt="Fire reaction"]';

async function openConversation(page: Page) {
	await installTauriShim(page, { platform: "macos" });
	await page.goto(CONVERSATION);
	await page.locator(MESSAGE_ROW).first().waitFor({ timeout: 60_000 });
}

function reactable(page: Page) {
	return page.locator(MESSAGE_ROW).filter({ hasText: REACTABLE });
}

test.describe("with a cursor", () => {
	test.use({ hasTouch: false });

	test("the menu offers the reaction as a button, since no finger can double-tap", async ({
		page,
	}) => {
		await openConversation(page);
		await reactable(page).click({ button: "right" });

		const react = page.getByRole("menuitem", REACT_BUTTON);
		await expect(react).toBeVisible();
		await expect(page.getByText(HINT)).toBeHidden();

		await react.click();

		await expect(page.getByRole("menuitem", REACT_BUTTON)).toBeHidden();
		await expect(reactable(page).locator(CHIP)).toBeVisible();
	});

	test("a reaction stays out of text selection while its bubble can be selected", async ({
		page,
	}) => {
		await openConversation(page);
		const chip = page.locator(CHIP).first();
		await chip.waitFor();

		const selectable = await chip.evaluate((image) =>
			[
				image.closest('[data-slot="message-bubble"]'),
				image.parentElement,
				image,
			].map((part) => part && getComputedStyle(part).userSelect),
		);

		expect(selectable).toEqual(["text", "none", "none"]);
	});

	test("our own message offers no reaction, in the menu or otherwise", async ({
		page,
	}) => {
		await openConversation(page);
		await page.getByRole("textbox").fill("nobody reacts to this");
		await page.getByRole("textbox").press("Enter");
		const own = page
			.locator(MESSAGE_ROW)
			.filter({ hasText: "nobody reacts to this" });
		await expect(own).toBeVisible();

		await own.click({ button: "right" });

		await expect(
			page.getByRole("menuitem", { name: "Reply" }),
		).toBeVisible();
		await expect(page.getByRole("menuitem", REACT_BUTTON)).toHaveCount(0);
		await expect(page.getByText(HINT)).toBeHidden();
	});
});

test("the menu header follows the pointer in use: a finger gets the double-tap hint, a hovering pen the button", async ({
	page,
}) => {
	await openConversation(page);
	const bubble = reactable(page);
	await bubble.scrollIntoViewIfNeeded();

	await hoverPen({ page, target: bubble });
	await bubble.tap();
	await bubble.dispatchEvent("contextmenu");

	await expect(page.getByText(HINT)).toBeVisible();
	await expect(page.getByRole("menuitem", REACT_BUTTON)).toBeHidden();

	await hoverPen({ page, target: page.getByText(HINT) });

	await expect(page.getByRole("menuitem", REACT_BUTTON)).toBeVisible();
	await expect(page.getByText(HINT)).toBeHidden();
});

test("a double tap still reacts on a touchscreen", async ({ page }) => {
	await openConversation(page);
	const bubble = reactable(page);
	await bubble.scrollIntoViewIfNeeded();
	const box = await bubble.boundingBox();
	if (!box) throw new Error("the reactable row has no box");

	const touch = await TrustedTouch.attach(page);
	const x = box.x + 40;
	const y = box.y + box.height / 2;
	await touch.start(x, y);
	await touch.end();
	await page.waitForTimeout(80);
	await touch.start(x, y);
	await touch.end();

	await expect(bubble.locator(CHIP)).toBeVisible();
	await expect(page.getByLabel("Cancel reply")).toHaveCount(0);
});

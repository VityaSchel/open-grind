import { expect, type Page, test } from "@playwright/test";

import { installTauriShim } from "./support/app";
import { type Keyboard, switchKeyboardAtOnce } from "./support/keyboard";
import {
	goToRightNow,
	RIGHT_NOW_FEED_TIMEOUT,
	rightNowJoinPill,
} from "./support/right-now";

const KEYBOARD_CLOSED: Keyboard = {
	viewport: { width: 384, height: 824 },
	insets: { top: 32, bottom: 24, left: 0, right: 0, ime: false },
};
const KEYBOARD_OPEN: Keyboard = {
	viewport: { width: 384, height: 480 },
	insets: { top: 32, bottom: 0, left: 0, right: 0, ime: true },
};

const postSheet = (page: Page) =>
	page.getByRole("dialog", { name: "Right Now" });

const sheetBounds = (page: Page) =>
	postSheet(page).evaluate((sheet) => {
		const { top, bottom } = sheet.getBoundingClientRect();
		return { top: Math.round(top), bottom: Math.round(bottom) };
	});

async function sheetAtRest(page: Page) {
	await expect(postSheet(page)).toBeVisible();
	await postSheet(page).evaluate((sheet) =>
		Promise.all(sheet.getAnimations().map(({ finished }) => finished)),
	);
	return sheetBounds(page);
}

test.use({ viewport: KEYBOARD_CLOSED.viewport });

test("a sheet is as tall after the Android keyboard closes as before it opened", async ({
	page,
}) => {
	test.setTimeout(240_000);
	await installTauriShim(page, { platform: "android" });
	await goToRightNow(page);
	await rightNowJoinPill(page).click({ timeout: RIGHT_NOW_FEED_TIMEOUT });
	await page
		.getByRole("alertdialog", { name: "Join Right Now?" })
		.getByRole("button", { name: "Join now" })
		.click();
	await switchKeyboardAtOnce(page, KEYBOARD_CLOSED);
	const before = await sheetAtRest(page);

	for (let opened = 1; opened <= 2; opened++) {
		await postSheet(page).getByRole("textbox").first().focus();
		await switchKeyboardAtOnce(page, KEYBOARD_OPEN);
		const typing = await sheetBounds(page);
		expect(typing.top).toBeGreaterThanOrEqual(0);
		expect(typing.bottom).toBeLessThanOrEqual(
			KEYBOARD_OPEN.viewport.height,
		);

		await switchKeyboardAtOnce(page, KEYBOARD_CLOSED);
		await expect.poll(() => sheetBounds(page)).toEqual(before);
	}
});

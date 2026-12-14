import { expect, type Page, test } from "@playwright/test";

import { DEV_SERVER_URL } from "../playwright.config";
import russianShell from "../src/lib/i18n/locales/ru/shell.json" with { type: "json" };
import { FIRST_ROUTE_COMPILE_MS, installTauriShim } from "./support/app";
import { APP_SETTINGS } from "./support/page-stack";
import { showRestingToast } from "./support/toast";

test.use({ baseURL: DEV_SERVER_URL });

const LANGUAGE_PAGE = `${APP_SETTINGS}/language`;
const HOTKEY = "Alt+T";
const TOAST_LABEL = "Region probe";
const TOAST_GONE_MS = 15_000;

test.describe.configure({ timeout: 180_000 });

const russian = (page: Page) =>
	page.getByRole("option", { name: "Russian Русский", exact: true });

async function openLanguagePage(page: Page): Promise<void> {
	await installTauriShim(page, { platform: "macos" });
	await page.goto(LANGUAGE_PAGE);
	await russian(page).waitFor({ timeout: FIRST_ROUTE_COMPILE_MS });
	await page.mouse.move(0, 0);
}

async function expectRegionThroughAToast(
	page: Page,
	{ name }: { name: string },
): Promise<void> {
	const region = page.getByRole("region", { name, exact: true });
	await expect(region).toHaveAttribute("aria-keyshortcuts", HOTKEY);
	const toast = await showRestingToast({
		page,
		edge: "bottom",
		label: TOAST_LABEL,
	});
	await expect(region).toHaveAttribute("aria-keyshortcuts", HOTKEY);
	await expect(toast).toHaveCount(0, { timeout: TOAST_GONE_MS });
	await expect(region).toHaveAttribute("aria-keyshortcuts", HOTKEY);
}

test("names the toast region in the UI language with its hotkey kept apart", async ({
	page,
}) => {
	await openLanguagePage(page);
	await expectRegionThroughAToast(page, { name: "Notifications" });

	await russian(page).click();
	await expect(page.locator("html")).toHaveAttribute("lang", "ru");
	await page.mouse.move(0, 0);
	await expectRegionThroughAToast(page, {
		name: russianShell.toaster.a11y.region,
	});
});

test("focuses the toaster on its hotkey", async ({ page }) => {
	await openLanguagePage(page);
	await showRestingToast({ page, edge: "bottom", label: TOAST_LABEL });

	await page.keyboard.press("Alt+KeyT");

	await expect(page.locator("[data-sonner-toaster]")).toBeFocused();
});

test("a touch screen hides the close button from sight and taps but not from screen readers", async ({
	page,
}) => {
	await openLanguagePage(page);
	await page.touchscreen.tap(1, 1);
	const toast = await showRestingToast({
		page,
		edge: "bottom",
		label: TOAST_LABEL,
	});
	const close = toast.getByRole("button", { name: "Close notification" });

	await expect(close).toHaveCSS("clip-path", "inset(50%)");
	const takesTaps = await close.evaluate((button) => {
		const { left, top, width, height } = button.getBoundingClientRect();
		return button.contains(
			document.elementFromPoint(left + width / 2, top + height / 2),
		);
	});
	expect(takesTaps).toBe(false);

	await close.evaluate((button: HTMLElement) => button.click());

	await expect(toast).toHaveAttribute("data-removed", "true");
});

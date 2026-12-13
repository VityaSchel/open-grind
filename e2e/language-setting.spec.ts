import { expect, type Page, test } from "@playwright/test";
import { readFileSync } from "node:fs";

import { DEV_SERVER_URL } from "../playwright.config";
import { PSEUDO_MESSAGE } from "../src/lib/i18n/fixtures/pseudo-message";
import { languageNamesOf } from "../src/lib/i18n/language-names";
import { SOURCE_LOCALE } from "../src/lib/i18n/syntax";
import { FIRST_ROUTE_COMPILE_MS, installTauriShim } from "./support/app";
import { installPersistentAppData } from "./support/app-data";
import { APP_SETTINGS } from "./support/page-stack";

test.use({ baseURL: DEV_SERVER_URL });

test.beforeEach(async ({ page }) => {
	await installTauriShim(page, { platform: "macos" });
	await installPersistentAppData(page);
});

const LANGUAGE_PAGE = `${APP_SETTINGS}/language`;

const listedLanguageNames = (() => {
	const shipped = readFileSync(
		new URL("../src/lib/i18n/shipped-files.ts", import.meta.url),
		"utf8",
	);
	const locales = [...shipped.matchAll(/\.\/locales\/([^/]+)\//g)].map(
		([, locale]) => locale!,
	);
	return languageNamesOf([SOURCE_LOCALE, ...locales]).map(
		({ english }) => english,
	);
})();

test.describe.configure({ timeout: 180_000 });

const shownLanguage = (page: Page) =>
	page.locator('[data-slot="language-setting-current"]');

const englishNames = (page: Page) =>
	page
		.locator('[data-slot="language-option"] [data-slot="item-title"]')
		.allTextContents();

const option = (page: Page, name: string) =>
	page.getByRole("option", { name, exact: true });

const subpageNavigation = (page: Page) =>
	page.locator("nav", { has: page.locator(`a[href="${APP_SETTINGS}"]`) });

const backToAppSettings = (page: Page) =>
	subpageNavigation(page).locator(`a[href="${APP_SETTINGS}"]`);

async function openLanguagePage(page: Page): Promise<string[]> {
	await page.locator(`a[href="${LANGUAGE_PAGE}"]`).click();
	await expect(page).toHaveURL(new RegExp(`${LANGUAGE_PAGE}$`));
	await option(page, "Russian Русский").waitFor({
		timeout: FIRST_ROUTE_COMPILE_MS,
	});
	return englishNames(page);
}

async function expectShownLanguage(
	page: Page,
	{ name, lang }: { name: string; lang: string },
): Promise<void> {
	await expect(shownLanguage(page)).toHaveText(name);
	await expect(shownLanguage(page)).toHaveAttribute("lang", lang);
}

test("switches to Russian and back from the Language page", async ({
	page,
}) => {
	await page.goto(APP_SETTINGS);
	await page
		.getByRole("link", { name: "Language English", exact: true })
		.waitFor({ timeout: FIRST_ROUTE_COMPILE_MS });
	await expectShownLanguage(page, { name: "English", lang: "en" });

	const names = await openLanguagePage(page);
	expect(names).toEqual(listedLanguageNames);
	expect(names).toContain("Russian");
	await expect(
		option(page, "English (United States) English"),
	).toHaveAttribute("aria-selected", "true");

	await option(page, "Russian Русский").click();

	await expect(page.locator("html")).toHaveAttribute("lang", "ru");
	await expect(option(page, "Russian Русский")).toHaveAttribute(
		"aria-selected",
		"true",
	);
	await expect(page).toHaveURL(new RegExp(`${LANGUAGE_PAGE}$`));
	expect(await englishNames(page)).toEqual(names);

	await backToAppSettings(page).click();
	await expect(page).toHaveURL(new RegExp(`${APP_SETTINGS}$`));
	await expectShownLanguage(page, { name: "Русский", lang: "ru" });

	await page.reload();
	await expect(page.locator("html")).toHaveAttribute("lang", "ru", {
		timeout: FIRST_ROUTE_COMPILE_MS,
	});
	await expectShownLanguage(page, { name: "Русский", lang: "ru" });

	expect(await openLanguagePage(page)).toEqual(names);
	await option(page, "English (United States) English").click();

	await expect(page.locator("html")).toHaveAttribute("lang", "en-US");
	expect(await englishNames(page)).toEqual(names);
	await backToAppSettings(page).click();
	await expectShownLanguage(page, { name: "English", lang: "en" });
});

test("words the Language page in the language shown but keeps its English names", async ({
	page,
}) => {
	await page.goto(LANGUAGE_PAGE);
	await subpageNavigation(page)
		.getByText("Language", { exact: true })
		.waitFor({ timeout: FIRST_ROUTE_COMPILE_MS });
	const names = await englishNames(page);

	await page.goto(`${LANGUAGE_PAGE}?locale=en-XA`);

	await expect(page.locator("html")).toHaveAttribute("lang", "en-XA");
	await expect(
		subpageNavigation(page).getByText(PSEUDO_MESSAGE),
	).toBeVisible();
	expect(await englishNames(page)).toEqual(names);
});

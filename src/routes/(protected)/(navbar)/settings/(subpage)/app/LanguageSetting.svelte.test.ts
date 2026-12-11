// @vitest-environment jsdom

import { cleanup, render, screen } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("#lib/i18n/shipped-files.ts", () => ({
	shippedFiles: Object.fromEntries(
		["de", "es-419", "pt-PT"].map((locale) => [
			`./locales/${locale}/common.json`,
			() => Promise.resolve({}),
		]),
	),
}));

import { PSEUDO_MESSAGE } from "#lib/i18n/fixtures/pseudo-message.ts";
import { setLocale, SOURCE_LOCALE } from "#lib/i18n/index.ts";
import LanguageSetting from "./LanguageSetting.svelte";

function shownLanguage(): HTMLElement {
	const current = document.querySelector<HTMLElement>(
		'[data-slot="language-setting-current"]',
	);
	if (current === null) throw new Error("No language is shown");
	return current;
}

afterEach(async () => {
	cleanup();
	await setLocale({ locale: SOURCE_LOCALE });
});

describe("LanguageSetting", () => {
	it("links to the Language page and names the language in itself", () => {
		render(LanguageSetting);

		const link = screen.getByRole("link", { name: "Language English" });
		expect(link.getAttribute("href")).toBe("/settings/app/language");
		expect(shownLanguage().textContent.trim()).toBe("English");
		expect(shownLanguage().getAttribute("lang")).toBe("en");
		expect(shownLanguage().getAttribute("translate")).toBe("no");
	});

	it.each([
		{ locale: "de-AT", own: "Deutsch", catalog: "de" },
		{ locale: "es-MX", own: "Español (Latinoamérica)", catalog: "es-419" },
		{ locale: "pt-AO", own: "Português (Portugal)", catalog: "pt-PT" },
		{ locale: "fr-CA", own: "English", catalog: "en" },
	])(
		"names the $catalog catalog while $locale shows",
		async ({ locale, own, catalog }) => {
			render(LanguageSetting);

			await setLocale({ locale });

			expect(shownLanguage().textContent.trim()).toBe(own);
			expect(shownLanguage().getAttribute("lang")).toBe(catalog);
		},
	);

	it("words its label in the active language", async () => {
		render(LanguageSetting);
		const label = screen.getByText("Language");

		await setLocale({ locale: "en-XA" });

		expect(label.textContent.trim()).toMatch(PSEUDO_MESSAGE);
	});
});

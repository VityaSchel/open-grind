import { expect, type Page, test } from "@playwright/test";

import { FIRST_ROUTE_COMPILE_MS, installTauriShim } from "./support/app";

const TAB_LABEL = '[data-slot="navbar-tab-label"]';

// Chromium scales text by this property only on a mobile page, and then just as
// the Android webview does for the system font size.
test.use({ viewport: { width: 390, height: 844 }, isMobile: true });

async function openWithText(
	page: Page,
	{ path, percent }: { path: string; percent: number },
): Promise<void> {
	await installTauriShim(page, { platform: "android" });
	await page.goto(path);
	await page
		.getByRole("navigation", { name: "Main" })
		.waitFor({ timeout: FIRST_ROUTE_COMPILE_MS });
	await page.evaluate((size) => {
		document.documentElement.style.setProperty(
			"text-size-adjust",
			`${size}%`,
		);
	}, percent);
}

const shownLabels = (page: Page) =>
	page
		.locator(TAB_LABEL)
		.evaluateAll((labels) =>
			labels
				.filter((label) => label.getBoundingClientRect().width > 2)
				.map((label) => ({
					text: label.textContent,
					cut: label.scrollWidth > label.clientWidth,
				})),
		);

const whole = (...texts: string[]) =>
	texts.map((text) => ({ text, cut: false }));

for (const { percent, labels } of [
	{ percent: 100, labels: ["Browse", "Right Now", "Interest", "Inbox"] },
	{ percent: 130, labels: ["Browse", "Right Now", "Interest", "Inbox"] },
	{ percent: 200, labels: ["Inbox"] },
]) {
	test(`tabs show whole labels at ${percent}% text`, async ({ page }) => {
		await openWithText(page, { path: "/chat", percent });

		await expect.poll(() => shownLabels(page)).toEqual(whole(...labels));
		const bar = page.getByRole("navigation", { name: "Main" });
		for (const name of [/^Browse/, /^Right Now/, /^Interest/, /^Inbox/])
			await expect(bar.getByRole("link", { name })).toHaveCount(1);
	});
}

test("App Settings rows hold their text at 200%", async ({ page }) => {
	await openWithText(page, { path: "/settings/app", percent: 200 });
	const rows = page.getByRole("main").getByRole("link");

	await expect(rows.first()).toBeVisible();
	const spills = await rows.evaluateAll((links) =>
		links.flatMap((link) => {
			const { right } = link.getBoundingClientRect();
			return [...link.querySelectorAll("*")]
				.filter((part) => part.getBoundingClientRect().right > right)
				.map((part) => part.textContent?.trim());
		}),
	);

	expect(spills).toEqual([]);
});

test("unread counts keep their whole digit at 200%", async ({ page }) => {
	await openWithText(page, { path: "/chat", percent: 200 });
	const badge = page.locator(
		'[data-slot="conversation-row"] [data-slot="badge"]',
	);

	await expect(badge.first()).toBeVisible();
	const heights = await badge
		.first()
		.evaluate((element) => ({
			box: element.clientHeight,
			line: Number.parseFloat(getComputedStyle(element).lineHeight),
		}));

	expect(heights.box).toBeGreaterThanOrEqual(heights.line);
});

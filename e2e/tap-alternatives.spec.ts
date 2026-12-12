import { expect, type Page, test } from "@playwright/test";

import { FIRST_ROUTE_COMPILE_MS, installTauriShim } from "./support/app";

test.use({
	viewport: { width: 390, height: 844 },
	hasTouch: true,
	isMobile: true,
});

async function open(page: Page, path: string): Promise<void> {
	await installTauriShim(page, { platform: "android" });
	await page.goto(path);
	await page
		.getByRole("navigation")
		.first()
		.waitFor({ timeout: FIRST_ROUTE_COMPILE_MS });
}

test("a tap on a number in the age wheel chooses it", async ({ page }) => {
	await open(page, "/settings/profile");
	const wheel = page.getByRole("slider", { name: "Age" });
	await wheel.scrollIntoViewIfNeeded();
	const before = Number(await wheel.getAttribute("aria-valuenow"));

	await wheel.getByText(String(before - 1), { exact: true }).tap();
	await expect(wheel).toHaveAttribute("aria-valuenow", String(before - 1));

	await wheel.getByText(String(before + 1), { exact: true }).tap();
	await expect(wheel).toHaveAttribute("aria-valuenow", String(before + 1));
});

test.describe("in split view", () => {
	test.use({ viewport: { width: 900, height: 700 } });

	test("a double tap on the list's splitter folds and unfolds the list", async ({
		page,
	}) => {
		await open(page, "/chat");
		const list = page.locator('[data-slot="conversations-scroller"]');
		const splitter = page.getByRole("separator", {
			name: "Resize conversation list",
		});
		await expect(list).toBeVisible();
		const wide = (await list.boundingBox())!.width;

		await splitter.tap();
		await splitter.tap();
		await expect
			.poll(async () => (await list.boundingBox())?.width ?? 0)
			.toBeLessThan(wide / 2);

		await splitter.tap();
		await page.waitForTimeout(500);
		await splitter.tap();
		await expect
			.poll(async () => (await list.boundingBox())?.width ?? 0)
			.toBeLessThan(wide / 2);

		await splitter.tap();
		await splitter.tap();
		await expect
			.poll(async () => (await list.boundingBox())?.width ?? 0)
			.toBeGreaterThan(wide / 2);
	});
});

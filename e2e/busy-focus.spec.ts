import { expect, type Locator, type Page, test } from "@playwright/test";

import { DEV_SERVER_URL } from "../playwright.config";
import { FIRST_ROUTE_COMPILE_MS, installTauriShim } from "./support/app";
import { failDemoRequests } from "./support/demo-faults";

const DEMO_PROFILE = "/profile/100001";

test.use({ baseURL: DEV_SERVER_URL });
test.describe.configure({ timeout: 180_000 });

async function openFailingReport(page: Page): Promise<Locator> {
	await installTauriShim(page, { platform: "macos" });
	await failDemoRequests(page, {
		pathPrefix: "/v3.1/flags",
		times: 5,
		status: 500,
	});
	await page.goto(DEMO_PROFILE);
	await page
		.getByRole("button", { name: "Profile menu" })
		.click({ timeout: FIRST_ROUTE_COMPILE_MS });
	await page.getByRole("menuitem", { name: "Report user" }).click();
	const sheet = page.getByRole("dialog", { name: "Report User" });
	await sheet.getByRole("radio", { name: "Spam" }).click();
	return sheet.getByRole("button", { name: "Submit report" });
}

const failure = (page: Page) => page.getByText("Couldn’t send report");
const hasRing = (button: Locator) =>
	button.evaluate((element) => element.matches(":focus-visible"));

test("a report that fails returns keyboard focus to its button", async ({
	page,
}) => {
	const submit = await openFailingReport(page);
	await submit.focus();

	await page.keyboard.press("Enter");

	await expect(failure(page)).toBeVisible();
	await expect(submit).toBeFocused();
	expect(await hasRing(submit)).toBe(true);
});

test("a report that fails after a tap shows no focus ring", async ({
	page,
}) => {
	const submit = await openFailingReport(page);

	await submit.tap();

	await expect(failure(page)).toBeVisible();
	await expect(submit).toBeFocused();
	expect(await hasRing(submit)).toBe(false);
});

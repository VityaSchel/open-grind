import { expect, test } from "@playwright/test";

import { FIRST_ROUTE_COMPILE_MS, installTauriShim } from "./support/app";
import { AVATAR_HOST, serveImages } from "./support/media";

test("an open photo stops redrawing once it has loaded", async ({ page }) => {
	await serveImages(page, AVATAR_HOST);
	await installTauriShim(page, { platform: "ios" });
	await page.goto("/profile/100004");
	const photo = page.locator(".carousel .item[href]").first();
	await photo.waitFor({ timeout: FIRST_ROUTE_COMPILE_MS });
	await photo.click();

	const viewer = page.locator(".pswp--open");
	await expect(
		viewer.locator(".pswp__img:not(.pswp__img--placeholder)").first(),
	).toBeVisible();
	await expect
		.poll(() =>
			viewer.evaluate(
				(element) =>
					element
						.getAnimations({ subtree: true })
						.filter(({ playState }) => playState === "running")
						.length,
			),
		)
		.toBe(0);
});

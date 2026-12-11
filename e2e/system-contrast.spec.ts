import AxeBuilder from "@axe-core/playwright";
import { expect, type Locator, type Page, test } from "@playwright/test";

import {
	DEMO_CONVERSATION,
	FIRST_ROUTE_COMPILE_MS,
	installTauriShim,
} from "./support/app";

const PROFILE = "/profile/100001";

async function open(
	page: Page,
	{ path, ready }: { path: string; ready: Locator },
): Promise<void> {
	await installTauriShim(page, { platform: "windows" });
	await page.goto(path);
	await ready.first().waitFor({ timeout: FIRST_ROUTE_COMPILE_MS });
}

async function faintTexts(page: Page): Promise<string[]> {
	const { violations } = await new AxeBuilder({ page })
		.withRules(["color-contrast"])
		.analyze();
	return violations.flatMap(({ nodes }) => nodes.map(({ html }) => html));
}

const fill = (control: Locator) =>
	control.evaluate((element) => getComputedStyle(element).backgroundColor);

test("the empty chat pane asks for a conversation in readable text", async ({
	page,
}) => {
	await page.setViewportSize({ width: 1280, height: 800 });
	const prompt = page.getByText("Select a conversation to start chatting");
	await open(page, { path: "/chat", ready: prompt });

	expect(
		(await faintTexts(page)).filter((html) => html.includes("Select a")),
	).toEqual([]);
});

test.describe("with the system's increased contrast", () => {
	for (const { name, path } of [
		{ name: "a profile", path: PROFILE },
		{ name: "a conversation", path: DEMO_CONVERSATION },
	]) {
		test(`${name} has no faint text`, async ({ page }) => {
			await page.emulateMedia({ contrast: "more" });
			await open(page, {
				path,
				ready: page.locator(
					'[data-slot="profile-field"], [role="article"]',
				),
			});

			expect(await faintTexts(page)).toEqual([]);
		});
	}
});

test.describe("in a Windows contrast theme", () => {
	test.beforeEach(({ page }) =>
		page.emulateMedia({ forcedColors: "active", contrast: "more" }),
	);

	test("a chosen option, an on switch and the current tab stand out", async ({
		page,
	}) => {
		await open(page, {
			path: "/settings/app/display",
			ready: page.getByRole("radio"),
		});
		expect(
			await fill(page.getByRole("radio", { name: "Metric" })),
		).not.toBe(await fill(page.getByRole("radio", { name: "Imperial" })));

		await open(page, {
			path: "/settings/app/privacy",
			ready: page.getByRole("switch"),
		});
		const off = page.getByRole("switch", { checked: false }).first();
		const on = page.getByRole("switch", { checked: true }).first();
		expect(await fill(on)).not.toBe(await fill(off));

		await open(page, {
			path: "/interest/taps",
			ready: page.getByRole("tab"),
		});
		const tabs = page.getByRole("navigation", { name: "Main" });
		expect(
			await fill(tabs.getByRole("link", { name: /^Interest/ })),
		).not.toBe(await fill(tabs.getByRole("link", { name: "Browse" })));
	});

	test("a slider shows its range and its thumb", async ({ page }) => {
		const range = page.locator('[data-slot="slider-range"]');
		await open(page, { path: "/settings/app/display", ready: range });
		const surface = await page.evaluate(() => {
			const probe = document.createElement("div");
			probe.style.backgroundColor = "Canvas";
			document.body.append(probe);
			return getComputedStyle(probe).backgroundColor;
		});

		expect(await fill(range)).not.toBe(surface);
		expect(await fill(page.locator('[data-slot="slider-thumb"]'))).not.toBe(
			surface,
		);
	});
});

import { expect, type Page, test } from "@playwright/test";

import { DEV_SERVER_URL } from "../playwright.config";
import {
	DEMO_CONVERSATION,
	FIRST_ROUTE_COMPILE_MS,
	installTauriShim,
} from "./support/app";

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
		.getByRole("navigation")
		.first()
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

for (const percent of [165, 200]) {
	test(`the tabs keep one width at ${percent}% text`, async ({ page }) => {
		await openWithText(page, { path: "/right-now", percent });
		await expect.poll(() => shownLabels(page)).toEqual(whole("Right Now"));

		const widths = await page
			.locator('[data-slot="navbar-tabs"]')
			.evaluate(async (tabs) => {
				const seen = new Set<number>();
				for (let frame = 0; frame < 20; frame++) {
					await new Promise((settled) =>
						requestAnimationFrame(settled),
					);
					seen.add(Math.round(tabs.getBoundingClientRect().width));
				}
				return [...seen];
			});

		expect(widths).toHaveLength(1);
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

const buttonsWithText = (page: Page) =>
	page
		.getByRole("button")
		.evaluateAll((buttons) =>
			buttons
				.filter(
					(button) =>
						button.textContent?.trim() !== "" &&
						button.checkVisibility({ visibilityProperty: true }),
				)
				.map((button) => ({
					height: button.getBoundingClientRect().height,
					line: Number.parseFloat(
						getComputedStyle(button).lineHeight,
					),
				})),
		);

for (const { percent, height } of [
	{ percent: 100, height: 36 },
	{ percent: 130, height: 36 },
	{ percent: 200, height: 48 },
]) {
	test(`inbox filters are ${height} px tall at ${percent}% text`, async ({
		page,
	}) => {
		await openWithText(page, { path: "/chat", percent });
		const filters = page.getByRole("toolbar", {
			name: "Conversation filters",
		});

		await expect
			.poll(() =>
				filters
					.getByRole("button", { name: "Unread" })
					.evaluate(
						(button) => button.getBoundingClientRect().height,
					),
			)
			.toBe(height);
		const { bottom } = await filters.evaluate((bar) =>
			bar.getBoundingClientRect().toJSON(),
		);
		const firstRow = await page
			.locator('[data-slot="conversation-row"]')
			.first()
			.boundingBox();
		expect(firstRow?.y).toBeGreaterThanOrEqual(bottom);
	});
}

test("buttons leave room around their text at 200%", async ({ page }) => {
	await openWithText(page, { path: "/settings", percent: 200 });
	await page.getByRole("button", { name: "Sign out" }).click();
	await expect(page.getByRole("alertdialog")).toBeVisible();

	await expect
		.poll(async () =>
			(await buttonsWithText(page)).filter(
				({ height, line }) => height < line + 8,
			),
		)
		.toEqual([]);
});

for (const { percent, size } of [
	{ percent: 85, size: 16 },
	{ percent: 100, size: 16 },
	{ percent: 200, size: 24 },
]) {
	test(`row icons are ${size} px at ${percent}% text`, async ({ page }) => {
		await openWithText(page, { path: "/settings/app", percent });
		const icon = page.getByRole("main").getByRole("link").locator("svg");

		await expect
			.poll(() =>
				icon
					.first()
					.evaluate((svg) => svg.getBoundingClientRect().width),
			)
			.toBe(size);
	});
}

test("the message box keeps its text clear of its icons at 200%", async ({
	page,
}) => {
	await openWithText(page, { path: DEMO_CONVERSATION, percent: 200 });
	const field = page.getByRole("textbox", { name: "Write a message" });
	await expect(field).toBeVisible();

	const { start, end } = await field.evaluate((box) => {
		const { left, right } = box.getBoundingClientRect();
		const { paddingLeft, paddingRight } = getComputedStyle(box);
		return {
			start: left + Number.parseFloat(paddingLeft),
			end: right - Number.parseFloat(paddingRight),
		};
	});
	const icon = (name: string) =>
		page.getByRole("button", { name }).locator("svg").boundingBox();
	const stickers = await icon("GIFs and stickers");
	const attach = await icon("Add attachment");

	expect(stickers!.x + stickers!.width).toBeLessThanOrEqual(start);
	expect(attach!.x).toBeGreaterThanOrEqual(end);
});

test("the Refresh button and its row grow with the text at 200% while TalkBack runs", async ({
	page,
}) => {
	await page.addInitScript(() => {
		window.__AndroidTalkBack = { running: () => true };
	});
	await openWithText(page, { path: "/chat", percent: 200 });
	const refresh = page.getByRole("button", { name: "Refresh", exact: true });
	await expect(refresh).toBeVisible();

	await expect
		.poll(() =>
			refresh.evaluate((button) => {
				const scroller = button
					.closest("[data-refresh-phase]")
					?.parentElement?.querySelector<HTMLElement>(
						'[data-slot="conversations-scroller"]',
					);
				const row = Number.parseFloat(
					scroller?.style.getPropertyValue("--refresh-inset-top") ??
						"",
				);
				const line = Number.parseFloat(
					getComputedStyle(button).lineHeight,
				);
				return (
					button.scrollWidth <= button.clientWidth &&
					button.getBoundingClientRect().height >= line &&
					row >= button.getBoundingClientRect().height + 24
				);
			}),
		)
		.toBe(true);
});

for (const percent of [200, 300]) {
	test(`the profile's message and Tap buttons stay on screen in Russian at ${percent}% text`, async ({
		page,
	}) => {
		await installTauriShim(page, { platform: "android" });
		await page.goto("/profile/100001?locale=ru");
		const bar = page.locator("nav:has(a[href^='/chat/'])");
		await bar.waitFor({ timeout: FIRST_ROUTE_COMPILE_MS });
		await page.evaluate((size) => {
			document.documentElement.style.setProperty(
				"text-size-adjust",
				`${size}%`,
			);
		}, percent);

		await expect
			.poll(() =>
				bar.evaluate(
					(nav) => nav.getAnimations({ subtree: true }).length,
				),
			)
			.toBe(0);

		const overflow = await bar.evaluate((nav) =>
			[...nav.querySelectorAll("a, button")]
				.map((control) => control.getBoundingClientRect())
				.filter((box) => box.width > 2)
				.map((box) => Math.max(0, box.right - innerWidth, -box.left)),
		);
		expect(Math.max(...overflow)).toBe(0);
	});
}

test.describe("on the dev server", () => {
	test.use({ baseURL: DEV_SERVER_URL });

	test("toasts grow with the iOS text size and put their buttons below the message", async ({
		page,
	}) => {
		await installTauriShim(page, { platform: "ios" });
		await page.goto("/settings");
		await page
			.getByRole("navigation")
			.first()
			.waitFor({ timeout: FIRST_ROUTE_COMPILE_MS });
		await page.evaluate(async () => {
			document.documentElement.style.setProperty("--text-scale", "2");
			const sonnerUrl = performance
				.getEntriesByType("resource")
				.map(({ name }) => name)
				.find((name) => name.includes("/svelte-sonner.js"))!;
			const { toast } = await import(/* @vite-ignore */ sonnerUrl);
			toast.error("Couldn’t refresh profiles", {
				duration: 60_000,
				action: { label: "Retry", onClick: () => {} },
				cancel: { label: "Copy details", onClick: () => {} },
			});
		});
		const toast = page.locator("[data-sonner-toast]");
		await expect(toast).toBeVisible();

		const layout = await toast.evaluate((element) => {
			const message = element
				.querySelector("[data-content]")!
				.getBoundingClientRect();
			const [copy, retry] = [
				...element.querySelectorAll("[data-button]"),
			].map((button) => button.getBoundingClientRect());
			return {
				fontSize: getComputedStyle(element).fontSize,
				buttonsTop: Math.min(copy!.top, retry!.top),
				messageBottom: message.bottom,
				buttonGap: retry!.left - copy!.right,
			};
		});
		expect(layout.fontSize).toBe("26px");
		expect(layout.buttonsTop).toBeGreaterThanOrEqual(layout.messageBottom);
		expect(layout.buttonGap).toBeLessThanOrEqual(8);
	});
});

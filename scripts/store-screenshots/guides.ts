import { chromium, type Locator, type Page } from "@playwright/test";
import sharp from "sharp";

import playwrightConfig from "../../playwright.config";
import { runPaletteCommand } from "../../e2e/support/app";
import { forwardOnlyDevServerErrors, startDemoServer } from "./demo-server";
import { GPU_COMPOSITING_ON_SWIFTSHADER, requireGpuCompositing } from "./gpu";
import { messagesFor, type Message } from "./messages";
import { launch } from "./scenes";

const GUIDE_DIR = Bun.fileURLToPath(
	new URL(
		"../../docs/content/guides/features/command-center/",
		import.meta.url,
	),
);
const VIEWPORT = { width: 480, height: 956 };
const SCALE = 2;
const APP_READY_TIMEOUT_MS = 120_000;
const PROFILE_ID = 852120758;
const PABLO_PROFILE_ID = 100777;
const GEOHASH = "u3buwp3k26wx";
const FILTER_QUERY = "?age=18-24&position=2,3";
const ISOLATED = "data-guide-capture";
const BLACK_THRESHOLD = 8;

async function steady(page: Page): Promise<void> {
	await page
		.locator("[data-sonner-toast]")
		.first()
		.waitFor({ state: "detached" });
	await page.waitForLoadState("networkidle");
	await page.evaluate(() => document.fonts.ready);
	await page.evaluate(
		() =>
			new Promise((resolve) =>
				requestAnimationFrame(() => requestAnimationFrame(resolve)),
			),
	);
}

async function onBlack(element: Locator): Promise<Buffer> {
	await element.evaluate(
		(node, name) => node.setAttribute(name, ""),
		ISOLATED,
	);
	const style = await element
		.page()
		.addStyleTag({
			content:
				"html, body { background: #000 !important; }" +
				"* { visibility: hidden !important; }" +
				`[${ISOLATED}], [${ISOLATED}] * { visibility: visible !important; }`,
		});
	try {
		await steady(element.page());
		return await element.screenshot({ animations: "disabled" });
	} finally {
		await style.evaluate((node) => (node as Element).remove());
		await element.evaluate(
			(node, name) => node.removeAttribute(name),
			ISOLATED,
		);
	}
}

async function capture(element: Locator, file: string): Promise<void> {
	const radius = await element.evaluate((node) => {
		const { width, height } = node.getBoundingClientRect();
		return Math.min(
			Number.parseFloat(getComputedStyle(node).borderTopLeftRadius),
			width / 2,
			height / 2,
		);
	});
	const trimmed = await sharp(await onBlack(element))
		.trim({ background: "#000000", threshold: BLACK_THRESHOLD })
		.toBuffer();
	const image = sharp(trimmed);
	const { width, height } = await image.metadata();
	const mask = Buffer.from(
		`<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}">` +
			`<rect width="${width}" height="${height}" rx="${radius * SCALE}" fill="#fff"/>` +
			`</svg>`,
	);
	const path = `${GUIDE_DIR}${file}`;
	await image
		.composite([{ input: mask, blend: "dest-in" }])
		.webp({ lossless: true })
		.toFile(path);
	console.log(`${path} ${width}x${height}`);
}

async function typeCommand(page: Page, command: string): Promise<Locator> {
	const input = page.getByRole("combobox");
	await input.fill(command);
	await page.getByRole("option").first().waitFor();
	await steady(page);
	return page.locator('[data-slot="dialog-content"]');
}

async function captureCommandCenter(page: Page, t: Message): Promise<void> {
	await page.goto("/");
	const trigger = page.getByRole("button", {
		name: t("common:commandDialog.a11y.title"),
	});
	await trigger.waitFor();
	await steady(page);
	await capture(trigger, "command-center-trigger.webp");

	await trigger.click();
	await page.getByRole("combobox").waitFor();
	await steady(page);
	await capture(
		page.locator('[data-slot="dialog-content"]'),
		"command-center-main.webp",
	);

	const shots: [string, string][] = [
		[
			`#${PROFILE_ID}`,
			"open-profile-by-id/command-center-open-profile-by-id.webp",
		],
		[
			FILTER_QUERY,
			"quick-filters-preset/command-center-quick-filters-preset.webp",
		],
		["/", "quick-go-to/command-center-quick-go-to.webp"],
		["@", "quick-warp/command-center-copy-geohash.webp"],
		[`@${GEOHASH}`, "quick-warp/command-center-quick-warp.webp"],
	];
	for (const [command, file] of shots) {
		await capture(await typeCommand(page, command), file);
	}
	await page.keyboard.press("Escape");
}

async function captureProfileMenu(page: Page, t: Message): Promise<void> {
	await page.goto(`/profile/${PABLO_PROFILE_ID}`);
	const button = page.getByRole("button", {
		name: t("profile:topNav.actionsMenu.a11y.trigger"),
	});
	await button.waitFor();
	await steady(page);
	await capture(button, "open-profile-by-id/profile-actions-button.webp");

	await button.click();
	const menu = page.locator('[data-slot="dropdown-menu-content"]');
	await menu.waitFor();
	await steady(page);
	await capture(menu, "open-profile-by-id/profile-actions-menu.webp");
}

const server = await startDemoServer();
try {
	const t = await messagesFor("en");
	const launchOptions = playwrightConfig.use?.launchOptions;
	const browser = await chromium.launch({
		...launchOptions,
		args: [...(launchOptions?.args ?? []), GPU_COMPOSITING_ON_SWIFTSHADER],
	});
	try {
		await requireGpuCompositing(browser);
		const context = await browser.newContext({
			baseURL: server.baseURL,
			viewport: VIEWPORT,
			deviceScaleFactor: SCALE,
			isMobile: true,
			hasTouch: true,
			reducedMotion: "reduce",
			colorScheme: "dark",
			locale: "en-US",
			timezoneId: "UTC",
		});
		context.setDefaultTimeout(APP_READY_TIMEOUT_MS);
		await forwardOnlyDevServerErrors({ context, baseURL: server.baseURL });
		const page = await context.newPage();
		await launch(page, t);
		await page.goto("/");
		await page
			.getByRole("button", { name: t("common:commandDialog.a11y.title") })
			.waitFor();
		await runPaletteCommand(page, `@${GEOHASH}`);
		await captureCommandCenter(page, t);
		await captureProfileMenu(page, t);
	} finally {
		await browser.close();
	}
} finally {
	await server.stop();
}

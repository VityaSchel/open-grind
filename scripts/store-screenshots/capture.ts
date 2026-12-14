import { existsSync } from "node:fs";

import { chromium } from "@playwright/test";

import playwrightConfig from "../../playwright.config";
import { forwardOnlyDevServerErrors, startDemoServer } from "./demo-server";
import { cropToDisplay, phoneDisplay } from "./display";
import { GPU_COMPOSITING_ON_SWIFTSHADER, requireGpuCompositing } from "./gpu";
import { messagesFor, STORE_LOCALES, type StoreLocale } from "./messages";
import { launch, scenes } from "./scenes";
import { settle } from "./settle";

const screenshotsDir = (store: string) =>
	Bun.fileURLToPath(
		new URL(
			`../../fastlane/metadata/android/${store}/images/phoneScreenshots/`,
			import.meta.url,
		),
	);
const STORE_IMAGES = "*.{png,jpg,jpeg}";
const APP_READY_TIMEOUT_MS = 120_000;

async function captureScenes({
	baseURL,
	locale,
}: {
	baseURL: string;
	locale: StoreLocale;
}) {
	const t = await messagesFor(locale.app);
	const launchOptions = playwrightConfig.use?.launchOptions;
	const browser = await chromium.launch({
		...launchOptions,
		args: [...(launchOptions?.args ?? []), GPU_COMPOSITING_ON_SWIFTSHADER],
	});
	try {
		await requireGpuCompositing(browser);
		const context = await browser.newContext({
			baseURL,
			...phoneDisplay,
			isMobile: true,
			hasTouch: true,
			reducedMotion: "reduce",
			colorScheme: "dark",
			locale: locale.store,
			timezoneId: "UTC",
		});
		context.setDefaultTimeout(APP_READY_TIMEOUT_MS);
		await forwardOnlyDevServerErrors({ context, baseURL });
		const page = await context.newPage();
		await launch(page, t);

		const captures: { file: string; image: Buffer }[] = [];
		for (const { file, open } of scenes) {
			await open(page, t);
			await settle(page);
			captures.push({ file, image: await page.screenshot() });
		}

		const cropper = await browser.newPage();
		return await Promise.all(
			captures.map(async ({ file, image }) => ({
				file,
				image: await cropToDisplay({ page: cropper, image }),
			})),
		);
	} finally {
		await browser.close();
	}
}

const server = await startDemoServer();
try {
	for (const locale of STORE_LOCALES) {
		const captures = await captureScenes({
			baseURL: server.baseURL,
			locale,
		});
		const dir = screenshotsDir(locale.store);
		if (existsSync(dir)) {
			for await (const stale of new Bun.Glob(STORE_IMAGES).scan(dir)) {
				await Bun.file(`${dir}${stale}`).delete();
			}
		}
		for (const { file, image } of captures) {
			await Bun.write(`${dir}${file}`, image);
			console.log(`${dir}${file}`);
		}
	}
} finally {
	await server.stop();
}

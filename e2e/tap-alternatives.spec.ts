import { expect, type Page, test } from "@playwright/test";

import { DEV_SERVER_URL } from "../playwright.config";
import {
	FIRST_ROUTE_COMPILE_MS,
	installTauriShim,
	TrustedTouch,
} from "./support/app";
import { TAP_ROW } from "./support/interest-pager";
import { CHAT_MEDIA_HOST, serveImages } from "./support/media";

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

test("a touch screen gets a Refresh button above the list, and a pull still refreshes", async ({
	page,
}) => {
	await open(page, "/interest/taps");
	const row = page.locator(TAP_ROW).first();
	await row.waitFor();
	const refresh = page.getByRole("button", { name: "Refresh", exact: true });
	const phase = page.locator("[data-refresh-phase]").first();

	await expect(refresh).toBeVisible();
	await refresh.tap();
	await expect(phase).toHaveAttribute("data-refresh-phase", "refreshing");
	await expect(phase).toHaveAttribute("data-refresh-phase", "idle", {
		timeout: 10_000,
	});
	await expect(refresh).toBeVisible();

	const box = (await row.boundingBox())!;
	const touch = await TrustedTouch.attach(page);
	const from = { x: box.x + box.width / 2, y: box.y + 10 };
	await touch.drag(
		page,
		from,
		{ x: from.x, y: from.y + 220 },
		{ release: false },
	);
	await expect(phase).toHaveAttribute("data-refresh-phase", "armed");
	await touch.end();
	await expect(phase).toHaveAttribute("data-refresh-phase", "refreshing");
	await expect(refresh).toBeVisible({ timeout: 10_000 });
});

test("a tap picks a profile photo up and another tap places it, and a drag leaves nothing picked up", async ({
	page,
}) => {
	await serveImages(page, CHAT_MEDIA_HOST);
	await open(page, "/settings/profile");
	const cells = page.locator('[data-slot="media-slot-cell"]');
	await cells.first().waitFor();
	const order = () =>
		cells
			.locator("img")
			.evaluateAll((images) =>
				images.map((image) => image.getAttribute("src") ?? ""),
			);
	const [first0, second0] = await order();

	await page
		.getByRole("button", { name: "Move: Profile photo in slot 1" })
		.tap();
	await expect(
		page.getByRole("button", { name: "Cancel move" }),
	).toBeVisible();
	await page.getByRole("button", { name: "Place at 2 of 2" }).tap();
	await expect(page.getByRole("button", { name: "Cancel move" })).toHaveCount(
		0,
	);
	await expect.poll(order).toEqual([second0, first0]);

	const first = (await cells.first().boundingBox())!;
	const second = (await cells.nth(1).boundingBox())!;
	const touch = await TrustedTouch.attach(page);
	const from = {
		x: first.x + first.width / 2,
		y: first.y + first.height / 2,
	};
	await touch.start(from.x, from.y);
	await page.waitForTimeout(500);
	await touch.drag(
		page,
		from,
		{ x: second.x + second.width / 2, y: second.y + second.height / 2 },
		{ steps: 12 },
	);
	await page.waitForTimeout(400);
	await expect(page.getByRole("button", { name: "Cancel move" })).toHaveCount(
		0,
	);
});

test("the photo viewer pages through an album with its arrows on a touch screen", async ({
	page,
}, testInfo) => {
	await serveImages(page, CHAT_MEDIA_HOST);
	await open(page, "/chat/100006:123456000");
	await page
		.getByRole("button", { name: "Open album", exact: true })
		.last()
		.tap();
	const dialog = page.getByRole("dialog");
	const next = dialog.getByRole("button", { name: "Next", exact: true });

	await expect(next).toBeVisible();
	await page.screenshot({ path: testInfo.outputPath("album-arrows.png") });
	await next.tap();
	await expect(page.getByText("2 / 3", { exact: true })).toBeVisible();
	await dialog.getByRole("button", { name: "Previous", exact: true }).tap();
	await expect(page.getByText("1 / 3", { exact: true })).toBeVisible();
});

test.describe("on the dev server", () => {
	test.use({ baseURL: DEV_SERVER_URL });

	test("a toast that never expires shows its close button on a touch screen", async ({
		page,
	}, testInfo) => {
		await open(page, "/settings");
		await page.evaluate(async () => {
			const toastModule = "/src/lib/api/persistent-error-toast.ts";
			const sonnerUrl = performance
				.getEntriesByType("resource")
				.map(({ name }) => name)
				.find((name) => name.includes("/svelte-sonner.js"))!;
			const [{ showPersistentErrorToast }, { toast }] = await Promise.all(
				[
					import(/* @vite-ignore */ toastModule),
					import(/* @vite-ignore */ sonnerUrl),
				],
			);
			showPersistentErrorToast({ id: "lasting", message: () => "Stays" });
			toast("Goes away", { duration: 60_000 });
		});
		const close = (text: string) =>
			page
				.locator("[data-sonner-toast]", { hasText: text })
				.locator("[data-close-button]");
		const tapArea = (text: string) =>
			close(text).evaluate((button) => getComputedStyle(button).clipPath);

		await expect(close("Stays")).toBeVisible();
		await page.screenshot({
			path: testInfo.outputPath("lasting-toast.png"),
		});
		expect(await tapArea("Stays")).toBe("none");
		expect(await tapArea("Goes away")).not.toBe("none");

		await close("Stays").tap();
		await expect(
			page.locator("[data-sonner-toast]", { hasText: "Stays" }),
		).toHaveCount(0);
	});
});

test("a full-height sticker sheet keeps its handle on top, and a tap on it brings the sheet down", async ({
	page,
}) => {
	await open(page, "/chat/100006:123456000");
	await page.getByRole("button", { name: "GIFs and stickers" }).tap();
	await page.getByRole("tab", { name: "Gaymoji" }).tap();
	const expand = page.getByRole("button", { name: "Expand panel" });
	await expand.tap();
	const collapse = page.getByRole("button", { name: "Collapse panel" });
	await expect(collapse).toBeVisible();

	await page
		.locator('[data-slot="sheet-scroller"]')
		.evaluate((scroller) => scroller.scrollBy(0, 600));
	await expect(collapse).toBeInViewport();
	const handleTop = await collapse.evaluate(
		(handle) => handle.getBoundingClientRect().top,
	);
	expect(handleTop).toBeLessThan(80);
	const uncovered = await collapse.evaluate((handle) => {
		const box = handle.getBoundingClientRect();
		return handle.contains(
			document.elementFromPoint(
				box.left + box.width / 2,
				box.top + box.height / 2,
			),
		);
	});
	expect(uncovered).toBe(true);

	await collapse.tap();
	await expect(
		page.getByRole("button", { name: "Expand panel" }),
	).toBeVisible();
});

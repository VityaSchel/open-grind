import {
	type CDPSession,
	expect,
	type Locator,
	type Page,
	type test,
} from "@playwright/test";

import type { SupportedPlatform } from "../../src/lib/platform/os";
import { serveDemoImages } from "./media";

export const DEMO_CONVERSATION_ID = "100001:123456000";
export const DEMO_CONVERSATION = `/chat/${DEMO_CONVERSATION_ID}`;
export const MESSAGE_ROW = '[role="article"]';
// only an incoming row pads its end, and only incoming rows swipe rightward
export const INCOMING_ROW = `${MESSAGE_ROW}.pe-3`;
export const EXPIRING_IMAGE = '[data-slot="expiring-image-message"]';
export const EXPIRED_IMAGE = '[data-slot="expiring-image-message-expired"]';
export const EXPIRING_VIDEO = '[data-slot="video-message"]';
export const DEMO_GEOHASH = "u33dc0cpgp00";
export const FIRST_ROUTE_COMPILE_MS = 120_000;
export const CLASSIC_SCROLLBARS: Parameters<typeof test.use>[0] = {
	launchOptions: ({ launchOptions }, use) =>
		use({ ...launchOptions, ignoreDefaultArgs: ["--hide-scrollbars"] }),
};

export const backLink = (page: Page) =>
	page.getByRole("link", { name: "Back", exact: true });
export const meTab = (page: Page) =>
	page.getByRole("link", { name: "Me", exact: true });

export const pathname = (page: Page) => page.evaluate(() => location.pathname);
export const historyDepth = (page: Page) => page.evaluate(() => history.length);
export const historyEntries = (page: Page) =>
	page.evaluate(() => ({
		index: navigation.currentEntry!.index,
		paths: navigation
			.entries()
			.map((entry) => (entry.url ? new URL(entry.url).pathname : "")),
	}));

export function fontLoaded(target: Locator): Promise<void> {
	return target.evaluate(async (node) => {
		const { fontStyle, fontWeight, fontSize, fontFamily } =
			getComputedStyle(node);
		await document.fonts.load(
			`${fontStyle} ${fontWeight} ${fontSize} ${fontFamily}`,
			node.textContent ?? "",
		);
	});
}

export function afterTwoFrames(page: Page): Promise<void> {
	return page.evaluate(
		() =>
			new Promise<void>((resolve) =>
				requestAnimationFrame(() =>
					requestAnimationFrame(() => resolve()),
				),
			),
	);
}

export function animationsFinished(
	layer: Locator,
	{ subtree = false } = {},
): Promise<unknown> {
	return layer.evaluate(
		(element, subtree) =>
			Promise.all(
				element
					.getAnimations({ subtree })
					.map(({ finished }) => finished),
			),
		subtree,
	);
}

export async function refreshRowSettled(scroller: Locator): Promise<void> {
	await expect
		.poll(() =>
			scroller.evaluate((element) =>
				["top", "bottom"].every(
					(edge) =>
						(parseFloat(
							element.style.getPropertyValue(
								`--refresh-inset-${edge}`,
							),
						) || 0) === 0,
				),
			),
		)
		.toBe(true);
	await scroller.evaluate((element) =>
		Promise.all(
			(
				element
					.querySelector(":scope > [data-refresh-content]")
					?.getAnimations() ?? []
			).map(({ finished }) => finished),
		),
	);
}

declare global {
	interface Window {
		__backSwipeArms?: boolean[];
		__backSwipeEdgeZones?: string[];
		__capturedInvokes?: Record<string, unknown[]>;
		__emitTauriEvent?: (event: string, payload: unknown) => void;
		__rendered?: Record<string, boolean>;
	}
}

export async function watchRendered(
	page: Page,
	{ selector }: { selector: string },
): Promise<() => Promise<boolean>> {
	await page.evaluate((selector) => {
		const rendered = (window.__rendered ??= {});
		rendered[selector] = false;
		new MutationObserver((records) => {
			const added = records.flatMap((record) => [...record.addedNodes]);
			if (
				added.some(
					(node) =>
						node instanceof Element &&
						(node.matches(selector) ||
							node.querySelector(selector) !== null),
				)
			) {
				rendered[selector] = true;
			}
		}).observe(document.body, { subtree: true, childList: true });
	}, selector);
	return () =>
		page.evaluate(
			(selector) => window.__rendered?.[selector] === true,
			selector,
		);
}

type TauriInternals = {
	transformCallback: (callback: unknown) => number;
	invoke: (cmd: string, args?: unknown, opts?: unknown) => Promise<unknown>;
};

// The demo websocket seeds nothing after load, so tests deliver late events
// over the same Tauri event channel the app already listens on.
export async function installEventInjection(page: Page): Promise<void> {
	await page.addInitScript(() => {
		const internals = (
			window as unknown as { __TAURI_INTERNALS__: TauriInternals }
		).__TAURI_INTERNALS__;
		const handlers = new Map<number, (event: unknown) => void>();
		const listenersByEvent = new Map<string, number[]>();
		let nextHandlerId = 1;

		internals.transformCallback = (callback: unknown) => {
			const id = nextHandlerId++;
			handlers.set(id, callback as (event: unknown) => void);
			return id;
		};

		const passThrough = internals.invoke;
		internals.invoke = (cmd: string, args?: unknown, opts?: unknown) => {
			if (cmd !== "plugin:event|listen")
				return passThrough(cmd, args, opts);
			const { event, handler } = (args ?? {}) as {
				event: string;
				handler: number;
			};
			listenersByEvent.set(event, [
				...(listenersByEvent.get(event) ?? []),
				handler,
			]);
			return Promise.resolve(handler);
		};

		window.__emitTauriEvent = (event: string, payload: unknown) => {
			for (const id of listenersByEvent.get(event) ?? [])
				handlers.get(id)?.({ event, id, payload });
		};
	});
}

export function emitTauriEvent(
	page: Page,
	{ event, payload }: { event: string; payload: unknown },
): Promise<void> {
	return page.evaluate(
		([name, data]) => window.__emitTauriEvent?.(name, data),
		[event, payload] as const,
	);
}

export function emitMessageSent(page: Page, payload: unknown): Promise<void> {
	return emitTauriEvent(page, {
		event: "grindr:chat_v1_message_sent",
		payload: {
			type: "chat.v1.message_sent",
			notificationId: null,
			ref: null,
			payload,
		},
	});
}

type MessageEnvelope = {
	messageId: string;
	conversationId: string;
	senderId: number;
	timestamp: number;
};

export function expiringImageMessage({
	envelope,
	spent = false,
}: {
	envelope: MessageEnvelope;
	spent?: boolean;
}) {
	return {
		type: "ExpiringImage",
		body: {
			mediaId: 910_900,
			width: 600,
			height: 800,
			url: spent
				? null
				: "https://picsum.photos/seed/expiring-image/600/800",
			duration: 10_000,
			viewsRemaining: spent ? 0 : 1,
			expiresAt: envelope.timestamp + 86_400_000,
			viewed: spent,
		},
		...envelope,
	};
}

export function expiringVideoMessage({
	envelope,
}: {
	envelope: MessageEnvelope;
}) {
	return {
		type: "Video",
		body: {
			mediaId: 900_001,
			url: "https://cdns.grindr.com/videos/chat/clip.mp4",
			contentType: "video/mp4",
			length: 8000,
			maxViews: 2,
			viewsRemaining: 2,
			looping: false,
		},
		...envelope,
	};
}

export async function captureInvokes(page: Page, command: string) {
	await page.evaluate((watched) => {
		if (!window.__capturedInvokes) {
			const captured: Record<string, unknown[]> = {};
			window.__capturedInvokes = captured;
			const internals = (
				window as unknown as { __TAURI_INTERNALS__: TauriInternals }
			).__TAURI_INTERNALS__;
			const passThrough = internals.invoke;
			internals.invoke = (cmd, args, opts) => {
				captured[cmd]?.push(args ?? null);
				return passThrough(cmd, args, opts);
			};
		}
		window.__capturedInvokes[watched] = [];
	}, command);
	return () =>
		page.evaluate(
			(watched) => window.__capturedInvokes?.[watched] ?? [],
			command,
		);
}

export async function captureOpenedUrls(page: Page) {
	const opened = await captureInvokes(page, "plugin:opener|open_url");
	return async () =>
		(await opened()).map((args) => (args as { url: string }).url);
}

export async function offerDisguises(
	page: Page,
	{ presets }: { presets: { id: string; name: string }[] },
): Promise<void> {
	await page.addInitScript((offered) => {
		const internals = (
			window as unknown as { __TAURI_INTERNALS__: TauriInternals }
		).__TAURI_INTERNALS__;
		const passThrough = internals.invoke;
		internals.invoke = (cmd, args, opts) =>
			cmd === "disguise_state"
				? Promise.resolve({
						available: true,
						current: "original",
						presets: offered,
						renameNeedsAdmin: false,
					})
				: passThrough(cmd, args, opts);
	}, presets);
}

export function flownIn(page: Page, button: string): Promise<unknown> {
	return page.evaluate(
		(selector) =>
			Promise.all(
				(
					document
						.querySelector(selector)
						?.parentElement?.getAnimations() ?? []
				).map((animation) => animation.finished.catch(() => undefined)),
			),
		button,
	);
}

export const GRID_READY_SELECTOR = '[aria-label="All filters"]';
export const GRID_SCROLLER = '[data-slot="grid-scroller"]';

export async function ensureGridLocation(page: Page): Promise<void> {
	const allFilters = page.locator(GRID_READY_SELECTOR);
	if ((await allFilters.count()) === 0) {
		await Promise.all([
			page.waitForEvent("framenavigated", {
				predicate: (frame) => frame === page.mainFrame(),
			}),
			// tinykeys reads navigator.platform, so the CI runner wants Control
			runPaletteCommand(page, `@${DEMO_GEOHASH}`),
		]);
		await page.getByRole("combobox").waitFor({ state: "detached" });
	}
	await allFilters.waitFor({ timeout: 60_000 });
}

export async function openGrid(page: Page): Promise<void> {
	await page.goto("/");
	await page
		.locator("nav a")
		.first()
		.waitFor({ timeout: FIRST_ROUTE_COMPILE_MS });
	await ensureGridLocation(page);
}

export async function commandCenterShortcut(page: Page): Promise<string> {
	const platform = await page.evaluate(() => navigator.platform);
	return /Mac|iPod|iPhone|iPad/.test(platform) ? "Meta+k" : "Control+k";
}

export async function runPaletteCommand(
	page: Page,
	command: string,
): Promise<void> {
	await page.keyboard.press(await commandCenterShortcut(page));
	const palette = page.getByRole("combobox");
	await palette.waitFor();
	await palette.fill(command);
	await page
		.locator(
			`[role="option"][data-value="${command}"][aria-selected="true"]`,
		)
		.waitFor();
	await page.keyboard.press("Enter");
}

export async function installTauriShim(
	page: Page,
	{
		platform,
		demoImages = true,
	}: { platform: SupportedPlatform; demoImages?: boolean },
): Promise<void> {
	if (demoImages) await serveDemoImages(page.context());
	await page.addInitScript((platformName: string) => {
		interface AppDataArgs {
			file?: string;
			content?: string;
		}

		const files = new Map<string, Uint8Array>();
		let menuResources = 0;

		const invoke = (cmd: string, args?: unknown): unknown => {
			const { file = "", content = "" } = (args ?? {}) as AppDataArgs;

			if (cmd.startsWith("plugin:event|")) return null;
			if (cmd === "set_back_swipe_armed") {
				const { armed, edgeZone } = args as {
					armed: boolean;
					edgeZone: string;
				};
				(window.__backSwipeArms ??= []).push(armed);
				(window.__backSwipeEdgeZones ??= []).push(edgeZone);
				return null;
			}
			if (cmd === "plugin:menu|new") {
				menuResources += 1;
				return [menuResources, `menu-${menuResources}`];
			}
			if (cmd === "read_app_data") {
				return files.get(file)?.slice().buffer ?? null;
			}
			if (cmd === "write_app_data") {
				files.set(
					file,
					Uint8Array.from(atob(content), (char) =>
						char.charCodeAt(0),
					),
				);
				return null;
			}
			if (cmd === "remove_app_data") {
				files.delete(file);
				return null;
			}
			return null;
		};

		Object.assign(window, {
			__TAURI_OS_PLUGIN_INTERNALS__: {
				eol: "\n",
				platform: platformName,
				version: "15.0",
				family: "unix",
				os_type: platformName,
				arch: "aarch64",
				exe_extension: "",
			},
			__TAURI_INTERNALS__: {
				convertFileSrc: (filePath: string, protocol = "asset") =>
					`${protocol}://localhost/${encodeURIComponent(filePath)}`,
				transformCallback: () => Math.floor(Math.random() * 1e9),
				metadata: {
					currentWindow: { label: "main" },
					currentWebview: { label: "main" },
				},
				invoke: (cmd: string, args?: unknown) =>
					Promise.resolve(invoke(cmd, args)),
			},
		});
	}, platform);
}

export class TrustedTouch {
	constructor(private readonly cdp: CDPSession) {}

	static async attach(page: Page): Promise<TrustedTouch> {
		return new TrustedTouch(await page.context().newCDPSession(page));
	}

	private send(type: string, points: { x: number; y: number }[]) {
		return this.cdp.send("Input.dispatchTouchEvent", {
			type,
			touchPoints: points.map((p) => ({ x: p.x, y: p.y, id: 1 })),
		} as never);
	}

	start(x: number, y: number) {
		return this.send("touchStart", [{ x, y }]);
	}

	move(x: number, y: number) {
		return this.send("touchMove", [{ x, y }]);
	}

	end() {
		return this.send("touchEnd", []);
	}

	cancel() {
		return this.send("touchCancel", []);
	}

	async drag(
		page: Page,
		from: { x: number; y: number },
		to: { x: number; y: number },
		{ steps = 20, holdMs = 16, release = true } = {},
	) {
		await this.start(from.x, from.y);
		for (let i = 1; i <= steps; i++) {
			await this.move(
				from.x + ((to.x - from.x) * i) / steps,
				from.y + ((to.y - from.y) * i) / steps,
			);
			await page.waitForTimeout(holdMs);
		}
		if (release) await this.end();
	}
}

function hitCenter(target: Locator): Promise<{ x: number; y: number } | null> {
	return target.evaluate((element) => {
		const { x, y, width, height } = element.getBoundingClientRect();
		const center = { x: x + width / 2, y: y + height / 2 };
		return element.contains(document.elementFromPoint(center.x, center.y))
			? center
			: null;
	});
}

export async function hoverPen({
	page,
	target,
}: {
	page: Page;
	target: Locator;
}): Promise<void> {
	await expect
		.poll(() => hitCenter(target), {
			message: "the pen target is the topmost element at its center",
		})
		.not.toBeNull();
	const center = await hitCenter(target);
	if (center === null) throw new Error("The pen target lost its center");
	const pen = await page.context().newCDPSession(page);
	await pen.send("Input.dispatchMouseEvent", {
		type: "mouseMoved",
		...center,
		pointerType: "pen",
		buttons: 0,
	});
	await pen.detach();
}

// One continuous gesture stream with a single lift, the shape a real trackpad
// sends; discrete mouse.wheel calls each carry their own instant scrollend.
export async function trackpadSwipe(
	page: Page,
	at: { x: number; y: number },
	{ xDistance = 0, yDistance = 0, speed = 400 } = {},
) {
	const cdp = await page.context().newCDPSession(page);
	await cdp.send("Input.synthesizeScrollGesture", {
		x: at.x,
		y: at.y,
		xDistance,
		yDistance,
		speed,
		preventFling: true,
		gestureSourceType: "mouse",
	} as never);
	await cdp.detach();
}

export function holdPagerAt(
	pager: Locator,
	{ progress }: { progress: number },
): Promise<void> {
	return pager.evaluate((node, heldAt) => {
		window.dispatchEvent(
			new TouchEvent("touchstart", {
				touches: [new Touch({ identifier: 0, target: node })],
			}),
		);
		node.style.scrollSnapType = "none";
		node.scrollLeft = Math.round(node.clientWidth * heldAt);
	}, progress);
}

export async function wheel(
	page: Page,
	at: { x: number; y: number },
	deltaY: number,
	{ steps = 1, gapMs = 16 } = {},
) {
	await page.mouse.move(at.x, at.y);
	for (let i = 0; i < steps; i++) {
		await page.mouse.wheel(0, deltaY);
		await page.waitForTimeout(gapMs);
	}
}

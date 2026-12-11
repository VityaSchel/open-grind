// @vitest-environment jsdom

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import { followSystemTextSize } from "./system-text-size";

const ADJUST = "-webkit-text-size-adjust";

let resized: () => void;
let systemBodyPx: number;
let observed: Element | null;

beforeEach(() => {
	systemBodyPx = 17;
	observed = null;
	vi.stubGlobal(
		"ResizeObserver",
		class {
			constructor(callback: () => void) {
				resized = callback;
			}
			observe(element: Element) {
				observed = element;
				resized();
			}
			disconnect() {}
		},
	);
	vi.spyOn(window, "getComputedStyle").mockImplementation(
		() => ({ fontSize: `${systemBodyPx}px` }) as CSSStyleDeclaration,
	);
});

afterEach(() => {
	resetPlatform();
	vi.restoreAllMocks();
	vi.unstubAllGlobals();
});

function adjustSpy() {
	const set = vi.spyOn(document.body.style, "setProperty");
	return () => set.mock.calls.findLast(([name]) => name === ADJUST)?.[1];
}

function choose(bodyPx: number): void {
	systemBodyPx = bodyPx;
	resized();
}

describe("the system text size on iOS", () => {
	beforeEach(() => runningOn("ios"));

	it("leaves text alone at the default size and follows changes while open", () => {
		const adjusted = adjustSpy();
		const release = followSystemTextSize();
		expect(adjusted()).toBe("100%");

		choose(34);
		expect(adjusted()).toBe("200%");
		choose(14);
		expect(Number.parseFloat(adjusted() ?? "")).toBeCloseTo(82.4, 1);
		release();
	});

	it("stops growing at twice the usual size", () => {
		const adjusted = adjustSpy();
		const release = followSystemTextSize();

		choose(53);

		expect(adjusted()).toBe("200%");
		release();
	});

	it("takes its gauge away again", () => {
		const release = followSystemTextSize();
		expect(observed?.isConnected).toBe(true);
		expect(observed?.getAttribute("aria-hidden")).toBe("true");

		release();

		expect(observed?.isConnected).toBe(false);
	});
});

it.each(["android", "linux", "macos", "windows"] as const)(
	"leaves text to the webview on %s",
	(platform) => {
		runningOn(platform);
		const adjusted = adjustSpy();

		followSystemTextSize()();

		expect(adjusted()).toBeUndefined();
		expect(observed).toBeNull();
	},
);

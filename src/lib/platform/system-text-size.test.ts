// @vitest-environment jsdom

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import { followSystemTextSize } from "./system-text-size";

const SCALE = "--text-scale";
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
	vi.stubGlobal("CSS", { supports: () => true });
	vi.spyOn(window, "getComputedStyle").mockImplementation(
		() => ({ fontSize: `${systemBodyPx}px` }) as CSSStyleDeclaration,
	);
});

afterEach(() => {
	resetPlatform();
	vi.restoreAllMocks();
	vi.unstubAllGlobals();
});

function scaleSpy() {
	const set = vi.spyOn(document.documentElement.style, "setProperty");
	return () => set.mock.calls.findLast(([name]) => name === SCALE)?.[1];
}

function choose(bodyPx: number): void {
	systemBodyPx = bodyPx;
	resized();
}

describe("the system text size on iOS", () => {
	beforeEach(() => runningOn("ios"));

	it("leaves text alone at the default size and follows changes while open", () => {
		const adjusted = scaleSpy();
		const release = followSystemTextSize();
		expect(adjusted()).toBe("1");
		expect(document.documentElement.style.getPropertyValue(ADJUST)).toBe(
			"none",
		);

		choose(34);
		expect(adjusted()).toBe("2");
		choose(14);
		expect(Number.parseFloat(adjusted() ?? "")).toBeCloseTo(0.824, 3);
		release();
	});

	it("stops growing at twice the usual size", () => {
		const adjusted = scaleSpy();
		const release = followSystemTextSize();

		choose(53);

		expect(adjusted()).toBe("2");
		release();
	});

	it("takes its gauge away again", () => {
		const release = followSystemTextSize();
		expect(observed?.isConnected).toBe(true);
		expect(observed?.getAttribute("aria-hidden")).toBe("true");

		release();

		expect(observed?.isConnected).toBe(false);
		expect(document.documentElement.style.getPropertyValue(SCALE)).toBe("");
		expect(document.documentElement.style.getPropertyValue(ADJUST)).toBe(
			"",
		);
	});
});

it.each(["android", "linux", "macos", "windows"] as const)(
	"leaves text to the webview on %s",
	(platform) => {
		runningOn(platform);
		const adjusted = scaleSpy();

		followSystemTextSize()();

		expect(adjusted()).toBeUndefined();
		expect(observed).toBeNull();
	},
);

it("leaves an engine without the system text styles alone on iOS", () => {
	runningOn("ios");
	vi.stubGlobal("CSS", { supports: () => false });
	const adjusted = scaleSpy();

	followSystemTextSize()();

	expect(adjusted()).toBeUndefined();
	expect(observed).toBeNull();
});

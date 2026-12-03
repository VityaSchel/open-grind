// @vitest-environment jsdom

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { invoke, following } = vi.hoisted(() => ({
	invoke: vi.fn<(command: string, args: unknown) => Promise<unknown>>(),
	following: new Map<unknown, () => void>(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@floating-ui/dom", () => ({
	autoUpdate: (element: unknown, _floating: null, update: () => void) => {
		following.set(element, update);
		update();
		return () => following.delete(element);
	},
}));

import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import { excludeFromSystemGestures } from "./gesture-exclusion";

const COMMAND = "voice_exclude_gesture";

function buttonAt({ x, y }: { x: number; y: number }) {
	const button = document.createElement("button");
	const moveTo = (at: { x: number; y: number }) => {
		button.getBoundingClientRect = () => new DOMRect(at.x, at.y, 32, 44);
	};
	moveTo({ x, y });
	return {
		button,
		moveTo: (at: { x: number; y: number }) => {
			moveTo(at);
			following.get(button)?.();
		},
	};
}

beforeEach(() => {
	invoke.mockResolvedValue(null);
});

afterEach(() => {
	resetPlatform();
	invoke.mockReset();
	following.clear();
});

describe("excludeFromSystemGestures on android", () => {
	beforeEach(() => runningOn("android"));

	it("excludes the element's box", () => {
		const { button } = buttonAt({ x: 320, y: 700 });

		const stop = excludeFromSystemGestures(button);

		expect(invoke).toHaveBeenCalledExactlyOnceWith(COMMAND, {
			rect: { x: 320, y: 700, width: 32, height: 44 },
		});
		stop();
	});

	it("follows the element, without repeating a box it already sent", () => {
		const { button, moveTo } = buttonAt({ x: 320, y: 700 });
		const stop = excludeFromSystemGestures(button);

		moveTo({ x: 320, y: 700 });
		expect(invoke).toHaveBeenCalledOnce();

		moveTo({ x: 320, y: 400 });
		expect(invoke).toHaveBeenLastCalledWith(COMMAND, {
			rect: { x: 320, y: 400, width: 32, height: 44 },
		});
		stop();
	});

	it("gives the edge back once stopped", () => {
		const { button } = buttonAt({ x: 320, y: 700 });

		excludeFromSystemGestures(button)();

		expect(invoke).toHaveBeenLastCalledWith(COMMAND, { rect: null });
		expect(following.size).toBe(0);
	});

	it("leaves the box of the element that took over alone", () => {
		const stopFirst = excludeFromSystemGestures(
			buttonAt({ x: 320, y: 700 }).button,
		);
		const stopSecond = excludeFromSystemGestures(
			buttonAt({ x: 320, y: 650 }).button,
		);
		invoke.mockClear();

		stopFirst();

		expect(invoke).not.toHaveBeenCalled();
		stopSecond();
	});

	it("survives a native side that refuses", async () => {
		const error = vi.spyOn(console, "error").mockImplementation(() => {});
		invoke.mockRejectedValue(new Error("no plugin"));

		const stop = excludeFromSystemGestures(
			buttonAt({ x: 320, y: 700 }).button,
		);

		await vi.waitFor(() => expect(error).toHaveBeenCalledTimes(1));
		stop();
		await vi.waitFor(() => expect(error).toHaveBeenCalledTimes(2));
		error.mockRestore();
	});
});

describe.each(["ios", "linux", "macos", "windows"] as const)(
	"excludeFromSystemGestures on %s",
	(platform) => {
		it("does nothing", () => {
			runningOn(platform);

			excludeFromSystemGestures(buttonAt({ x: 320, y: 700 }).button)();

			expect(invoke).not.toHaveBeenCalled();
			expect(following.size).toBe(0);
		});
	},
);

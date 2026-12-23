import { afterEach, beforeEach, expect, it, vi } from "vitest";

const { invokeMock, connectMock } = vi.hoisted(() => ({
	invokeMock: vi.fn<(command: string, args?: unknown) => Promise<unknown>>(),
	connectMock: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", async (importOriginal) => ({
	...(await importOriginal<typeof import("@tauri-apps/api/core")>()),
	invoke: invokeMock,
}));
vi.mock("#lib/ws.svelte.ts", () => ({ ws: { connect: connectMock } }));
vi.mock("#lib/platform/regional-settings.ts", () => ({
	startRegionalSettings: () => Promise.resolve(),
}));
vi.mock("#lib/platform/app-language.ts", () => ({
	startLanguage: () => Promise.resolve(),
}));

import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import { init } from "../../hooks.client";

beforeEach(() => {
	runningOn("android");
	invokeMock.mockReset();
	invokeMock.mockResolvedValue(null);
	connectMock.mockReset();
});

afterEach(() => {
	resetPlatform();
	vi.restoreAllMocks();
});

it("every page discards recordings of earlier pages before anything else", async () => {
	let invokedFirst = false;
	connectMock.mockImplementation(() => {
		invokedFirst = invokeMock.mock.calls.length === 1;
	});
	await init();
	expect(invokeMock.mock.calls).toEqual([
		["voice_cancel", { attempt: null }],
		["set_app_active", { active: true }],
	]);
	expect(invokedFirst).toBe(true);
});

it("a page starts even when the voice recorder cannot be reached", async () => {
	vi.spyOn(console, "error").mockImplementation(() => {});
	invokeMock.mockRejectedValue(new Error("ipc"));
	await init();
	expect(connectMock).toHaveBeenCalledTimes(1);
});

it("a page starts even when the voice recorder never answers", async () => {
	invokeMock.mockReturnValue(new Promise(() => {}));
	await init();
	expect(connectMock).toHaveBeenCalledTimes(1);
});

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { PSEUDO_MESSAGE } from "#lib/i18n/fixtures/pseudo-message.ts";
import { setLocale, SOURCE_LOCALE } from "#lib/i18n/index.ts";
import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import { watchHelperNotices } from "./helper-notices";

const mocks = vi.hoisted(() => ({
	listen: vi.fn(),
	unlisten: vi.fn(),
	toastError: vi.fn(),
	handlers: new Map<string, (event: { payload: unknown }) => void>(),
}));

vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
vi.mock("svelte-sonner", () => ({ toast: { error: mocks.toastError } }));

const STOPPED =
	"Fast Mode stopped because Open Grind’s server failed its security check.";
const OUTDATED = "Update Open Grind to keep Fast Mode notifications.";
const DAMAGED = "Fast Mode stopped working. Set it up again.";
const MISSING = "Open Grind Notifications isn’t installed";

function deliver(event: string): void {
	const handler = mocks.handlers.get(event);
	if (handler === undefined) throw new Error(`Nothing listens to ${event}`);
	handler({ payload: null });
}

beforeEach(() => {
	vi.resetAllMocks();
	mocks.handlers.clear();
	mocks.listen.mockImplementation(
		(event: string, handler: (event: { payload: unknown }) => void) => {
			mocks.handlers.set(event, handler);
			return Promise.resolve(mocks.unlisten);
		},
	);
	runningOn("ios");
});

afterEach(async () => {
	resetPlatform();
	await setLocale({ locale: SOURCE_LOCALE });
});

describe("the helper notices on iOS", () => {
	it("says Fast Mode stopped when the helper’s server fails its security check", () => {
		watchHelperNotices();

		deliver("push-helper-stopped");

		expect(mocks.toastError).toHaveBeenCalledExactlyOnceWith(STOPPED, {
			id: "push-helper-stopped",
		});
	});

	it("asks for an update when the helper’s server runs an unapproved image", () => {
		watchHelperNotices();

		deliver("push-helper-outdated");

		expect(mocks.toastError).toHaveBeenCalledExactlyOnceWith(OUTDATED, {
			id: "push-helper-outdated",
		});
	});

	it("asks to set Fast Mode up again when its ledger was damaged", () => {
		watchHelperNotices();

		deliver("push-helper-damaged");

		expect(mocks.toastError).toHaveBeenCalledExactlyOnceWith(DAMAGED, {
			id: "push-helper-damaged",
		});
	});

	it("says the helper isn’t installed when Fast Mode can’t be turned on again without it", () => {
		watchHelperNotices();

		deliver("push-helper-missing");

		expect(mocks.toastError).toHaveBeenCalledExactlyOnceWith(MISSING, {
			id: "push-helper-missing",
		});
	});

	it("keeps each notice under its own toast", () => {
		watchHelperNotices();

		deliver("push-helper-stopped");
		deliver("push-helper-outdated");
		deliver("push-helper-damaged");
		deliver("push-helper-missing");
		deliver("push-helper-stopped");

		expect(mocks.toastError.mock.calls).toEqual([
			[STOPPED, { id: "push-helper-stopped" }],
			[OUTDATED, { id: "push-helper-outdated" }],
			[DAMAGED, { id: "push-helper-damaged" }],
			[MISSING, { id: "push-helper-missing" }],
			[STOPPED, { id: "push-helper-stopped" }],
		]);
	});

	it("stops listening to every notice when released", async () => {
		const release = watchHelperNotices();

		release();

		await vi.waitFor(() => expect(mocks.unlisten).toHaveBeenCalledTimes(4));
	});

	it("words each notice in the active locale", async () => {
		watchHelperNotices();
		await setLocale({ locale: "en-XA" });

		deliver("push-helper-stopped");
		deliver("push-helper-outdated");
		deliver("push-helper-damaged");
		deliver("push-helper-missing");

		expect(mocks.toastError).toHaveBeenCalledTimes(4);
		for (const [message] of mocks.toastError.mock.calls)
			expect(message).toMatch(PSEUDO_MESSAGE);
	});
});

describe("the helper notices elsewhere", () => {
	it.each(["android", "linux", "macos", "windows"] as const)(
		"listen for nothing on %s",
		(platform) => {
			runningOn(platform);

			watchHelperNotices()();

			expect(mocks.listen).not.toHaveBeenCalled();
			expect(mocks.unlisten).not.toHaveBeenCalled();
		},
	);
});

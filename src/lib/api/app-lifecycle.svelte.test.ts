import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
	callMethod: vi.fn<(method: string, args?: unknown) => Promise<unknown>>(),
	invoke: vi.fn<(command: string, args?: unknown) => Promise<unknown>>(),
}));

vi.mock("#lib/api/methods.ts", () => ({ callMethod: mocks.callMethod }));
vi.mock("@tauri-apps/api/core", async (importOriginal) => ({
	...(await importOriginal<typeof import("@tauri-apps/api/core")>()),
	invoke: mocks.invoke,
}));

import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import { setVisibility } from "#lib/test/visibility.ts";
import { appLifecycle, UNFINISHED_PATIENCE_MS } from "./app-lifecycle.svelte";

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

function allowedSuspensions(): number {
	return mocks.invoke.mock.calls.filter(
		([command]) => command === "allow_suspension",
	).length;
}

const toldNative = () => mocks.callMethod.mock.calls.map(([, args]) => args);

function unfinishedDelivery() {
	const delivery = Promise.withResolvers<void>();
	appLifecycle.finishBeforeSuspending(delivery.promise);
	return delivery;
}

beforeEach(() => {
	mocks.callMethod.mockResolvedValue(null);
	mocks.invoke.mockResolvedValue(null);
});

afterEach(async () => {
	setVisibility("visible");
	await settle();
	vi.clearAllMocks();
	resetPlatform();
});

describe("a page that starts after an earlier one was cleared in the background", () => {
	it.each(["ios", "android"] as const)(
		"tells native on %s that the app is active again",
		(platform) => {
			runningOn(platform);

			appLifecycle.start();

			expect(toldNative()).toEqual([{ active: true }]);
		},
	);

	it("waits until it is shown when it starts hidden", async () => {
		runningOn("ios");
		vi.spyOn(document, "visibilityState", "get").mockReturnValueOnce(
			"hidden",
		);

		appLifecycle.start();
		expect(appLifecycle.active).toBe(false);
		expect(toldNative()).toEqual([]);

		setVisibility("visible");
		await settle();
		expect(appLifecycle.active).toBe(true);
		expect(toldNative()).toEqual([{ active: true }]);
	});

	it("tells native nothing on a desktop, where hiding never deactivates", () => {
		runningOn("macos");

		appLifecycle.start();

		expect(toldNative()).toEqual([]);
	});
});

describe("appLifecycle on iOS", () => {
	it("lets iOS, and only iOS, suspend the app once it has deactivated", async () => {
		runningOn("android");
		setVisibility("hidden");
		await settle();
		setVisibility("visible");
		await settle();
		expect(allowedSuspensions()).toBe(0);

		runningOn("ios");
		const deactivation = Promise.withResolvers<null>();
		mocks.callMethod.mockReturnValueOnce(deactivation.promise);

		setVisibility("hidden");
		await settle();

		expect(mocks.callMethod).toHaveBeenCalledWith("set_app_active", {
			active: false,
		});
		expect(allowedSuspensions()).toBe(0);

		deactivation.resolve(null);
		await settle();

		expect(allowedSuspensions()).toBe(1);
	});

	it("keeps the app awake until work it was asked to finish is done", async () => {
		runningOn("ios");
		const work = Promise.withResolvers<void>();
		appLifecycle.finishBeforeSuspending(work.promise);

		setVisibility("hidden");
		await settle();
		expect(allowedSuspensions()).toBe(0);

		work.resolve();
		await settle();
		expect(allowedSuspensions()).toBe(1);
	});

	it("lets only the latest trip to the background suspend the app", async () => {
		runningOn("ios");
		const first = Promise.withResolvers<null>();
		const latest = Promise.withResolvers<null>();
		mocks.callMethod
			.mockReturnValueOnce(first.promise)
			.mockReturnValueOnce(Promise.resolve(null))
			.mockReturnValueOnce(latest.promise);

		setVisibility("hidden");
		await settle();
		setVisibility("visible");
		await settle();
		setVisibility("hidden");
		await settle();

		first.resolve(null);
		await settle();
		expect(allowedSuspensions()).toBe(0);

		latest.resolve(null);
		await settle();
		expect(allowedSuspensions()).toBe(1);
	});
});

describe.each(["android", "ios"] as const)("hiding the app on %s", (os) => {
	beforeEach(() => {
		vi.useFakeTimers();
		runningOn(os);
	});

	afterEach(async () => {
		setVisibility("visible");
		await vi.advanceTimersByTimeAsync(UNFINISHED_PATIENCE_MS);
		vi.useRealTimers();
	});

	it("deactivates it at once when nothing is being delivered", () => {
		setVisibility("hidden");

		expect(toldNative()).toEqual([{ active: false }]);
		expect(appLifecycle.active).toBe(false);
	});

	it.each([
		[
			"arrived",
			(delivery: PromiseWithResolvers<void>) => delivery.resolve(),
		],
		[
			"failed",
			(delivery: PromiseWithResolvers<void>) =>
				delivery.reject(new Error("offline")),
		],
	])(
		"deactivates it once everything under way has %s",
		async (_how, settle) => {
			const [first, last] = [unfinishedDelivery(), unfinishedDelivery()];

			setVisibility("hidden");
			settle(first);
			await vi.advanceTimersByTimeAsync(UNFINISHED_PATIENCE_MS - 1);
			expect(toldNative()).toEqual([]);

			settle(last);
			await vi.advanceTimersByTimeAsync(0);
			expect(toldNative()).toEqual([{ active: false }]);
		},
	);

	it("stops its own polling at once even while something is being delivered", () => {
		const delivery = unfinishedDelivery();

		setVisibility("hidden");

		expect(appLifecycle.active).toBe(false);
		delivery.resolve();
	});

	it("waits for a delivery no longer than ten seconds", async () => {
		const delivery = unfinishedDelivery();

		setVisibility("hidden");
		await vi.advanceTimersByTimeAsync(9999);
		expect(toldNative()).toEqual([]);
		await vi.advanceTimersByTimeAsync(1);

		expect(toldNative()).toEqual([{ active: false }]);
		delivery.resolve();
	});

	it("never deactivates an app that is back before its delivery arrived", async () => {
		const delivery = unfinishedDelivery();

		setVisibility("hidden");
		await vi.advanceTimersByTimeAsync(UNFINISHED_PATIENCE_MS - 1);
		setVisibility("visible");
		delivery.resolve();
		await vi.advanceTimersByTimeAsync(UNFINISHED_PATIENCE_MS);

		expect(toldNative()).toEqual([{ active: true }]);
		expect(appLifecycle.active).toBe(true);
	});

	it("gives a delivery its full time again when the app is hidden again", async () => {
		const delivery = unfinishedDelivery();

		setVisibility("hidden");
		await vi.advanceTimersByTimeAsync(UNFINISHED_PATIENCE_MS / 2);
		setVisibility("visible");
		setVisibility("hidden");
		mocks.callMethod.mockClear();
		await vi.advanceTimersByTimeAsync(UNFINISHED_PATIENCE_MS - 1);
		expect(toldNative()).toEqual([]);
		await vi.advanceTimersByTimeAsync(1);

		expect(toldNative()).toEqual([{ active: false }]);
		delivery.resolve();
	});

	it("leaves nothing to wait for once a delivery arrived", async () => {
		unfinishedDelivery().resolve();
		await vi.advanceTimersByTimeAsync(0);

		setVisibility("hidden");

		expect(toldNative()).toEqual([{ active: false }]);
	});

	it("deactivates first when the app slept through the wait", async () => {
		const delivery = unfinishedDelivery();

		setVisibility("hidden");
		vi.setSystemTime(Date.now() + UNFINISHED_PATIENCE_MS);
		setVisibility("visible");
		await vi.advanceTimersByTimeAsync(0);

		expect(toldNative()).toEqual([{ active: false }, { active: true }]);
		delivery.resolve();
	});

	it("stays inactive when hidden again while it wakes up from such a sleep", async () => {
		const delivery = unfinishedDelivery();
		const overdue = Promise.withResolvers<null>();
		mocks.callMethod.mockReturnValueOnce(overdue.promise);

		setVisibility("hidden");
		vi.setSystemTime(Date.now() + UNFINISHED_PATIENCE_MS);
		setVisibility("visible");
		delivery.resolve();
		await vi.advanceTimersByTimeAsync(0);
		setVisibility("hidden");
		overdue.resolve(null);
		await vi.advanceTimersByTimeAsync(0);

		expect(toldNative()).toEqual([{ active: false }, { active: false }]);
	});
});

describe("hiding the app on iOS while a message is being delivered", () => {
	beforeEach(() => {
		vi.useFakeTimers();
		runningOn("ios");
	});

	afterEach(() => {
		vi.useRealTimers();
	});

	it("lets it be suspended only after it deactivated and the message arrived", async () => {
		const delivery = unfinishedDelivery();
		const order: string[] = [];
		mocks.callMethod.mockImplementation((method) => {
			order.push(method);
			return Promise.resolve(null);
		});
		mocks.invoke.mockImplementation((command) => {
			order.push(command);
			return Promise.resolve(null);
		});

		setVisibility("hidden");
		await vi.advanceTimersByTimeAsync(0);
		expect(order).toEqual([]);
		delivery.resolve();
		await vi.advanceTimersByTimeAsync(0);

		expect(order).toEqual(["set_app_active", "allow_suspension"]);
	});

	it("stays awake past the ten seconds for a message that is still on its way", async () => {
		const delivery = unfinishedDelivery();

		setVisibility("hidden");
		await vi.advanceTimersByTimeAsync(2 * UNFINISHED_PATIENCE_MS);
		expect(allowedSuspensions()).toBe(0);

		delivery.resolve();
		await vi.advanceTimersByTimeAsync(0);
		expect(allowedSuspensions()).toBe(1);
	});

	it("is not suspended when it is back before the message arrived", async () => {
		const delivery = unfinishedDelivery();

		setVisibility("hidden");
		await vi.advanceTimersByTimeAsync(0);
		setVisibility("visible");
		delivery.resolve();
		await vi.advanceTimersByTimeAsync(UNFINISHED_PATIENCE_MS);

		expect(allowedSuspensions()).toBe(0);
	});
});

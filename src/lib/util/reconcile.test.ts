import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { runningOn } from "#lib/test/platform.ts";
import { setVisibility } from "#lib/test/visibility.ts";
import type { ReconcileHandler } from "./reconcile";

const {
	callMethodMock,
	connectedHandlers,
	droppedHandlers,
	rejectedHandlers,
	awaitHomeLocationMock,
} = vi.hoisted(() => ({
	callMethodMock: vi.fn(() =>
		Promise.resolve({ profileId: 1, expiresAt: null, stale: false }),
	),
	connectedHandlers: [] as (() => void)[],
	droppedHandlers: [] as ((skipped: number) => void)[],
	rejectedHandlers: [] as ((eventType: string) => void)[],
	awaitHomeLocationMock: vi.fn(() => Promise.resolve()),
}));

vi.mock("#lib/api/methods.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/methods.ts")>()),
	callMethod: callMethodMock,
}));
vi.mock("#lib/entitlements/honduras-hold.ts", () => ({
	awaitHomeLocation: awaitHomeLocationMock,
}));
vi.mock("#lib/ws.svelte.ts", () => ({
	ws: {
		onConnected(handler: () => void) {
			connectedHandlers.push(handler);
			return Promise.resolve(vi.fn());
		},
		onEventsDropped(handler: (skipped: number) => void) {
			droppedHandlers.push(handler);
			return Promise.resolve(vi.fn());
		},
		onEventRejected(handler: (eventType: string) => void) {
			rejectedHandlers.push(handler);
			return vi.fn();
		},
	},
}));

const SECOND_MS = 1000;
const MINUTE_MS = 60 * SECOND_MS;

const flushMockSubscriptions = () => vi.advanceTimersByTimeAsync(0);

async function freshReconciler() {
	connectedHandlers.length = 0;
	droppedHandlers.length = 0;
	rejectedHandlers.length = 0;
	vi.resetModules();
	const { reconciler } = await import("./reconcile");
	await flushMockSubscriptions();
	return reconciler;
}

function dropEvents(skipped: number) {
	const [handler] = droppedHandlers;
	if (!handler) throw new Error("nothing subscribed to ws:events-dropped");
	handler(skipped);
}

function reconnect() {
	const [handler] = connectedHandlers;
	if (!handler) throw new Error("nothing subscribed to ws:connected");
	handler();
}

async function hideFor(awayMs: number) {
	setVisibility("hidden");
	await vi.advanceTimersByTimeAsync(awayMs);
	setVisibility("visible");
	await flushMockSubscriptions();
}

beforeEach(() => {
	runningOn("macos");
});

describe("Reconciler resync after dropped websocket events", () => {
	beforeEach(() => {
		vi.useFakeTimers();
		vi.spyOn(console, "warn").mockImplementation(() => undefined);
	});

	afterEach(() => {
		vi.useRealTimers();
		vi.restoreAllMocks();
	});

	it("reconciles immediately when no reconcile is in the throttle window", async () => {
		const reconciler = await freshReconciler();
		const handler = vi.fn();
		reconciler.subscribe(handler);

		dropEvents(3);
		await flushMockSubscriptions();

		expect(handler).toHaveBeenCalledTimes(1);
	});

	it("defers a resync that lands inside the throttle window instead of dropping it", async () => {
		const reconciler = await freshReconciler();
		const handler = vi.fn();
		reconciler.subscribe(handler);

		dropEvents(3);
		await flushMockSubscriptions();
		expect(handler).toHaveBeenCalledTimes(1);

		await vi.advanceTimersByTimeAsync(1200);
		dropEvents(7);
		await flushMockSubscriptions();
		expect(handler).toHaveBeenCalledTimes(1);

		await vi.advanceTimersByTimeAsync(800);
		expect(handler).toHaveBeenCalledTimes(2);
	});

	it("resyncs after a websocket event is rejected as unparsable", async () => {
		const reconciler = await freshReconciler();
		const handler = vi.fn();
		reconciler.subscribe(handler);

		rejectedHandlers.forEach((rejected) => rejected("tap.v1.tap_sent"));
		await flushMockSubscriptions();

		expect(handler).toHaveBeenCalledTimes(1);
	});

	it("coalesces a burst of drops into a single resync", async () => {
		const reconciler = await freshReconciler();
		const handler = vi.fn();
		reconciler.subscribe(handler);

		dropEvents(3);
		await flushMockSubscriptions();
		expect(handler).toHaveBeenCalledTimes(1);

		await vi.advanceTimersByTimeAsync(1000);
		dropEvents(256);
		dropEvents(256);
		dropEvents(256);

		await vi.advanceTimersByTimeAsync(2000);
		expect(handler).toHaveBeenCalledTimes(2);
	});

	it("skips the pending resync when a reconnect reconcile lands after the drop and already covers it", async () => {
		const reconciler = await freshReconciler();
		const handler = vi.fn();
		reconciler.subscribe(handler);

		dropEvents(3);
		await flushMockSubscriptions();
		expect(handler).toHaveBeenCalledTimes(1);

		await vi.advanceTimersByTimeAsync(1200);
		dropEvents(7);

		await vi.advanceTimersByTimeAsync(800);
		reconnect();
		reconnect();
		await flushMockSubscriptions();
		expect(handler).toHaveBeenCalledTimes(2);

		await vi.advanceTimersByTimeAsync(2000);
		expect(handler).toHaveBeenCalledTimes(2);
	});
});

describe("Reconciler on returning to the app", () => {
	beforeEach(() => {
		vi.useFakeTimers();
	});

	afterEach(() => {
		vi.useRealTimers();
	});

	it("leaves desktop data alone when the window was hidden for under five minutes", async () => {
		const reconciler = await freshReconciler();
		const handler = vi.fn();
		reconciler.subscribe(handler);

		await hideFor(5 * MINUTE_MS - SECOND_MS);

		expect(handler).not.toHaveBeenCalled();
	});

	it("reconciles on desktop once the window was hidden for five minutes", async () => {
		const reconciler = await freshReconciler();
		const handler = vi.fn();
		reconciler.subscribe(handler);

		await hideFor(5 * MINUTE_MS);

		expect(handler).toHaveBeenCalledTimes(1);
	});

	it("measures each desktop absence on its own instead of adding short ones up", async () => {
		const reconciler = await freshReconciler();
		const handler = vi.fn();
		reconciler.subscribe(handler);

		await hideFor(3 * MINUTE_MS);
		await vi.advanceTimersByTimeAsync(10 * MINUTE_MS);
		await hideFor(3 * MINUTE_MS);
		expect(handler).not.toHaveBeenCalled();

		await hideFor(5 * MINUTE_MS);
		expect(handler).toHaveBeenCalledTimes(1);
	});

	it("reconciles on mobile after any absence, however short", async () => {
		runningOn("android");
		const reconciler = await freshReconciler();
		const handler = vi.fn();
		reconciler.subscribe(handler);

		await hideFor(3 * SECOND_MS);

		expect(handler).toHaveBeenCalledTimes(1);
	});

	it("reconciles a hidden desktop window on a websocket reconnect and not again on a quick return", async () => {
		const reconciler = await freshReconciler();
		const handler = vi.fn();
		reconciler.subscribe(handler);
		reconnect();

		setVisibility("hidden");
		await vi.advanceTimersByTimeAsync(30 * SECOND_MS);
		reconnect();
		await flushMockSubscriptions();
		expect(handler).toHaveBeenCalledTimes(1);

		await vi.advanceTimersByTimeAsync(3 * SECOND_MS);
		setVisibility("visible");
		await flushMockSubscriptions();
		expect(handler).toHaveBeenCalledTimes(1);
	});
});

describe("Reconciler causes", () => {
	beforeEach(() => {
		vi.useFakeTimers();
		vi.spyOn(console, "warn").mockImplementation(() => undefined);
		runningOn("android");
	});

	afterEach(() => {
		vi.useRealTimers();
		vi.restoreAllMocks();
	});

	async function subscribed() {
		const reconciler = await freshReconciler();
		const handler = vi.fn();
		const onFoldedResume = vi.fn();
		reconciler.subscribe(handler, { onFoldedResume });
		reconnect();
		return { handler, onFoldedResume };
	}

	it("tells handlers what started each reconcile", async () => {
		const { handler, onFoldedResume } = await subscribed();

		reconnect();
		await flushMockSubscriptions();
		await vi.advanceTimersByTimeAsync(2 * SECOND_MS);
		dropEvents(1);
		await flushMockSubscriptions();
		await vi.advanceTimersByTimeAsync(2 * SECOND_MS);
		await hideFor(SECOND_MS);

		expect(handler.mock.calls).toEqual([
			["reconnect"],
			["resync"],
			["resume"],
		]);
		expect(onFoldedResume).not.toHaveBeenCalled();
	});

	it("hands a return to the app right after a reconnect only to the catch-up handlers", async () => {
		const { handler, onFoldedResume } = await subscribed();

		setVisibility("hidden");
		await vi.advanceTimersByTimeAsync(10 * SECOND_MS);
		reconnect();
		await flushMockSubscriptions();
		setVisibility("visible");
		await flushMockSubscriptions();

		expect(handler.mock.calls).toEqual([["reconnect"]]);
		expect(onFoldedResume).toHaveBeenCalledOnce();
	});

	it("lets a folded return catch up only once the round it folds into handed its handlers out", async () => {
		const { handler, onFoldedResume } = await subscribed();
		const order: string[] = [];
		handler.mockImplementation(() => void order.push("round"));
		onFoldedResume.mockImplementation(() => void order.push("catch-up"));
		setVisibility("hidden");
		await vi.advanceTimersByTimeAsync(10 * SECOND_MS);
		let answerSession!: () => void;
		callMethodMock.mockImplementationOnce(
			() =>
				new Promise((resolve) => {
					answerSession = () =>
						resolve({
							profileId: 1,
							expiresAt: null,
							stale: false,
						});
				}),
		);
		reconnect();
		await flushMockSubscriptions();
		setVisibility("visible");
		await flushMockSubscriptions();
		expect(order).toEqual([]);

		answerSession();
		await flushMockSubscriptions();

		expect(order).toEqual(["round", "catch-up"]);
	});

	it("runs the reconnect that completes a return however soon it comes, but only that one", async () => {
		const { handler, onFoldedResume } = await subscribed();

		await hideFor(SECOND_MS);
		reconnect();
		await flushMockSubscriptions();
		await vi.advanceTimersByTimeAsync(SECOND_MS);
		reconnect();
		await flushMockSubscriptions();

		expect(handler.mock.calls).toEqual([["resume"], ["reconnect"]]);
		expect(onFoldedResume).not.toHaveBeenCalled();
	});

	it("still refreshes a second return that comes soon after the first one's reconnect", async () => {
		const { handler, onFoldedResume } = await subscribed();

		await hideFor(SECOND_MS);
		await vi.advanceTimersByTimeAsync(SECOND_MS);
		reconnect();
		await flushMockSubscriptions();
		await hideFor(SECOND_MS);

		expect(handler.mock.calls).toEqual([
			["resume"],
			["reconnect"],
			["resume"],
		]);
		expect(onFoldedResume).not.toHaveBeenCalled();
	});

	it("drops a second return to the app inside the throttle window", async () => {
		const { handler, onFoldedResume } = await subscribed();

		await hideFor(SECOND_MS);
		await hideFor(SECOND_MS / 2);

		expect(handler.mock.calls).toEqual([["resume"]]);
		expect(onFoldedResume).not.toHaveBeenCalled();
	});
});

describe("Reconciler on the reconnect that completes a return", () => {
	beforeEach(() => {
		vi.useFakeTimers({ now: MINUTE_MS });
		runningOn("android");
	});

	afterEach(() => {
		vi.useRealTimers();
	});

	async function subscribed() {
		const reconciler = await freshReconciler();
		const shown = { from: Date.now() - MINUTE_MS };
		const lands = () => {
			shown.from = Date.now();
			return Promise.resolve();
		};
		const handler = vi.fn<ReconcileHandler>(lands);
		const liveHandler = vi.fn<ReconcileHandler>();
		reconciler.subscribe(handler, {
			landedSince: (time) => shown.from >= time,
		});
		reconciler.subscribe(liveHandler);
		reconnect();
		return { shown, handler, liveHandler };
	}

	async function reconnectAfter(ms: number) {
		await vi.advanceTimersByTimeAsync(ms);
		reconnect();
		await flushMockSubscriptions();
	}

	it.each([1, 3, 58])(
		"repeats only what has live events when the connection is back after %i s",
		async (seconds) => {
			const { handler, liveHandler } = await subscribed();

			await hideFor(SECOND_MS);
			await reconnectAfter(seconds * SECOND_MS);

			expect(handler.mock.calls).toEqual([["resume"]]);
			expect(liveHandler.mock.calls).toEqual([["resume"], ["reconnect"]]);
		},
	);

	it("refreshes everything when the connection took over a minute", async () => {
		const { handler } = await subscribed();

		await hideFor(SECOND_MS);
		await reconnectAfter(MINUTE_MS);

		expect(handler.mock.calls).toEqual([["resume"], ["reconnect"]]);
	});

	it.each([1, 3])(
		"refreshes everything on the next connection loss, after a first reconnect at %i s",
		async (seconds) => {
			const { handler } = await subscribed();

			await hideFor(SECOND_MS);
			await reconnectAfter(seconds * SECOND_MS);
			expect(handler.mock.calls).toEqual([["resume"]]);

			await reconnectAfter(5 * SECOND_MS);
			expect(handler.mock.calls).toEqual([["resume"], ["reconnect"]]);
		},
	);

	it("does not overtake a return that still waits for the home location", async () => {
		const { handler, liveHandler } = await subscribed();
		const backHome = Promise.withResolvers<void>();
		awaitHomeLocationMock.mockReturnValueOnce(backHome.promise);

		await hideFor(SECOND_MS);
		await reconnectAfter(SECOND_MS);
		expect(liveHandler).not.toHaveBeenCalled();

		backHome.resolve();
		await flushMockSubscriptions();
		expect(handler.mock.calls).toEqual([["resume"]]);
		expect(liveHandler.mock.calls).toEqual([["resume"], ["reconnect"]]);
	});

	it("refreshes everything on a connection that comes back once the app was left again", async () => {
		const { handler } = await subscribed();
		await hideFor(SECOND_MS);
		await vi.advanceTimersByTimeAsync(10 * SECOND_MS);

		setVisibility("hidden");
		await reconnectAfter(3 * SECOND_MS);
		setVisibility("visible");
		await flushMockSubscriptions();

		expect(handler.mock.calls).toEqual([["resume"], ["reconnect"]]);
	});

	it("refreshes everything on the first connection loss after a return that came before any connection", async () => {
		const reconciler = await freshReconciler();
		const handler = vi.fn<ReconcileHandler>();
		reconciler.subscribe(handler, { landedSince: () => true });

		await hideFor(SECOND_MS);
		await reconnectAfter(3 * SECOND_MS);
		expect(handler.mock.calls).toEqual([["resume"]]);

		await reconnectAfter(10 * SECOND_MS);
		expect(handler.mock.calls).toEqual([["resume"], ["reconnect"]]);
	});

	it.each([1, 3])(
		"repeats a refresh that failed on the return %i s earlier, though one before it landed",
		async (seconds) => {
			const { handler } = await subscribed();
			await hideFor(SECOND_MS);
			await vi.advanceTimersByTimeAsync(10 * SECOND_MS);
			handler.mockImplementationOnce(() => Promise.resolve());

			await hideFor(SECOND_MS);
			await reconnectAfter(seconds * SECOND_MS);

			expect(handler.mock.calls).toEqual([
				["resume"],
				["resume"],
				["reconnect"],
			]);
		},
	);

	it.each([
		{ outcome: "lands", calls: [["resume"]] },
		{ outcome: "fails", calls: [["resume"], ["reconnect"]] },
	])(
		"waits for a refresh still running, which $outcome",
		async ({ outcome, calls }) => {
			const { shown, handler } = await subscribed();
			const refresh = Promise.withResolvers<void>();
			handler.mockImplementationOnce(() => refresh.promise);

			await hideFor(SECOND_MS);
			const returnedAt = Date.now();
			await reconnectAfter(3 * SECOND_MS);
			expect(handler).toHaveBeenCalledOnce();

			if (outcome === "lands") {
				shown.from = returnedAt;
				refresh.resolve();
			} else refresh.reject(new Error("offline"));
			await flushMockSubscriptions();
			expect(handler.mock.calls).toEqual(calls);
		},
	);

	it("starts nothing for an account that signed out while it waited", async () => {
		const { handler } = await subscribed();
		const { clearAccountCaches } =
			await import("#lib/api/account-caches.ts");
		const refresh = Promise.withResolvers<void>();
		handler.mockImplementationOnce(() => refresh.promise);

		await hideFor(SECOND_MS);
		await reconnectAfter(3 * SECOND_MS);
		clearAccountCaches();
		refresh.resolve();
		await flushMockSubscriptions();

		expect(handler.mock.calls).toEqual([["resume"]]);
	});

	it("refreshes what the return never reached because the session could not be checked", async () => {
		const { handler } = await subscribed();
		callMethodMock.mockRejectedValue(new Error("no answer"));
		await hideFor(SECOND_MS);
		callMethodMock.mockResolvedValue({
			profileId: 1,
			expiresAt: null,
			stale: false,
		});

		await reconnectAfter(3 * SECOND_MS);

		expect(handler.mock.calls).toEqual([["reconnect"]]);
	});
});

describe("Reconciler while the profile is away from home", () => {
	beforeEach(() => {
		vi.useFakeTimers();
	});

	afterEach(() => {
		vi.useRealTimers();
	});

	it("refetches only once the profile is back home", async () => {
		const backHome = Promise.withResolvers<void>();
		awaitHomeLocationMock.mockReturnValueOnce(backHome.promise);
		const reconciler = await freshReconciler();
		const handler = vi.fn();
		reconciler.subscribe(handler);

		reconnect();
		reconnect();
		await flushMockSubscriptions();
		expect(handler).not.toHaveBeenCalled();

		backHome.resolve();
		await flushMockSubscriptions();
		expect(handler).toHaveBeenCalledOnce();
	});
});

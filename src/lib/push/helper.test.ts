import { beforeEach, describe, expect, it, vi } from "vitest";

import {
	cancelHelperPairing,
	followHelperNotices,
	followHelperState,
	helperState,
	turnOffHelper,
	turnOnHelper,
} from "./helper";

const mocks = vi.hoisted(() => ({
	invoke: vi.fn<(command: string, args?: unknown) => Promise<unknown>>(),
	listen: vi.fn(),
	unlisten: vi.fn(),
	handlers: new Map<string, (event: { payload: unknown }) => void>(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));

const STATES = [
	"notApplicable",
	"unavailable",
	"notInstalled",
	"off",
	"pairing",
	"paired",
	"pairAgain",
	"missing",
	"stopped",
	"outdated",
	"damaged",
] as const;

const COMMANDS = [
	["push_helper_state", helperState],
	["push_helper_turn_on", turnOnHelper],
	["push_helper_cancel", cancelHelperPairing],
	["push_helper_turn_off", turnOffHelper],
] as const;

function deliver({ event, payload }: { event: string; payload?: unknown }) {
	mocks.handlers.get(event)?.({ payload });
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
});

describe("the helper commands", () => {
	it.each(COMMANDS)(
		"%s answers the state Rust settled on",
		async (command, call) => {
			mocks.invoke.mockResolvedValue({ state: "pairing" });

			await expect(call()).resolves.toBe("pairing");
			expect(mocks.invoke).toHaveBeenCalledExactlyOnceWith(command);
		},
	);

	it.each(STATES)("reads the %s state", async (state) => {
		mocks.invoke.mockResolvedValue({ state });

		await expect(helperState()).resolves.toBe(state);
	});

	it.each([
		["an unknown state", { state: "enrolled" }],
		["a bare state", "off"],
		["no answer", null],
		["a missing state", {}],
	])("rejects %s", async (_, answer) => {
		mocks.invoke.mockResolvedValue(answer);

		await expect(helperState()).rejects.toThrow();
	});

	it.each(COMMANDS)("%s passes the app error through", async (_, call) => {
		const failure = { kind: "Push", message: { reason: "failed" } };
		mocks.invoke.mockRejectedValue(failure);

		await expect(call()).rejects.toBe(failure);
	});
});

describe("following the helper state", () => {
	it("hands each published state to the handler", () => {
		const handler = vi.fn();
		followHelperState(handler);

		deliver({ event: "push-helper-state", payload: { state: "paired" } });
		deliver({ event: "push-helper-state", payload: { state: "off" } });

		expect(handler.mock.calls).toEqual([["paired"], ["off"]]);
	});

	it("drops a payload with an unknown state", () => {
		const handler = vi.fn();
		followHelperState(handler);

		deliver({ event: "push-helper-state", payload: { state: "enrolled" } });
		deliver({ event: "push-helper-state", payload: null });

		expect(handler).not.toHaveBeenCalled();
	});

	it("stops listening when told to", async () => {
		const stop = followHelperState(vi.fn());

		stop();

		await vi.waitFor(() => expect(mocks.unlisten).toHaveBeenCalledOnce());
	});
});

describe("following helper notices", () => {
	it("names each notice Rust sends", () => {
		const handler = vi.fn();
		followHelperNotices(handler);

		deliver({ event: "push-helper-stopped" });
		deliver({ event: "push-helper-outdated" });
		deliver({ event: "push-helper-damaged" });
		deliver({ event: "push-helper-missing" });
		deliver({ event: "push-helper-stopped" });

		expect(handler.mock.calls).toEqual([
			["stopped"],
			["outdated"],
			["damaged"],
			["missing"],
			["stopped"],
		]);
	});

	it("listens on the notice events only", () => {
		followHelperNotices(vi.fn());
		followHelperState(vi.fn());

		expect(mocks.listen.mock.calls.map(([event]) => event)).toEqual([
			"push-helper-stopped",
			"push-helper-outdated",
			"push-helper-damaged",
			"push-helper-missing",
			"push-helper-state",
		]);
	});

	it("ignores the state event", () => {
		const handler = vi.fn();
		followHelperNotices(handler);

		deliver({ event: "push-helper-state", payload: { state: "outdated" } });

		expect(handler).not.toHaveBeenCalled();
	});

	it("stops listening to every notice event when told to", async () => {
		const stop = followHelperNotices(vi.fn());

		stop();

		await vi.waitFor(() => expect(mocks.unlisten).toHaveBeenCalledTimes(4));
	});
});

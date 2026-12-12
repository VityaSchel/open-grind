import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { resetPlatform, runningOn } from "#lib/test/platform.ts";

const invoke = vi.hoisted(() =>
	vi.fn<(command: string, args?: unknown) => Promise<unknown>>(),
);

vi.mock("@tauri-apps/api/core", () => ({ Channel: class {}, invoke }));
vi.mock("#lib/updates/index.ts", () => ({
	getInstalledVersion: vi.fn(() => Promise.resolve(null)),
}));

async function freshModule() {
	vi.resetModules();
	return await import("./index");
}

beforeEach(() => {
	vi.clearAllMocks();
	invoke.mockResolvedValue(null);
	runningOn("android");
});

afterEach(() => {
	resetPlatform();
});

describe("the Fast Mode source commands", () => {
	it.each(["addon", "relay"] as const)(
		"reads %s as the configured source",
		async (source) => {
			invoke.mockResolvedValue(source);
			const module = await freshModule();

			expect(await module.currentFastSource()).toBe(source);
			expect(invoke).toHaveBeenCalledWith("push_fast_source");
		},
	);

	it("reads a missing answer as no source", async () => {
		const module = await freshModule();

		expect(await module.currentFastSource()).toBeNull();
	});

	it("refuses a source it does not know", async () => {
		invoke.mockResolvedValue("hosted");
		const module = await freshModule();

		await expect(module.currentFastSource()).rejects.toThrow();
	});

	it("records the chosen source by name", async () => {
		const module = await freshModule();

		await module.setFastSource("relay");

		expect(invoke).toHaveBeenCalledWith("push_set_fast_source", {
			source: "relay",
		});
	});

	it("reads a missing Google Play services answer as absent", async () => {
		const module = await freshModule();

		expect(await module.playServicesAvailable()).toBe(false);
		invoke.mockResolvedValue(true);
		expect(await module.playServicesAvailable()).toBe(true);
	});
});

describe("the push server commands", () => {
	it("calls each command by its native name", async () => {
		const module = await freshModule();

		await module.enableRelay();
		await module.registerRelay();
		await module.unregisterRelay();
		await module.cancelRelaySetup();
		await module.forgetRelay();
		await module.dropRelayOrphans();

		expect(invoke.mock.calls.map(([command]) => command)).toEqual([
			"push_relay_enable",
			"push_relay_register",
			"push_relay_unregister",
			"push_relay_cancel",
			"push_relay_forget",
			"push_relay_drop_orphans",
		]);
	});

	it("reads the host and privacy policy of the server the app is built for", async () => {
		const server = {
			host: "push.opengrind.org",
			official: true,
			privacyPolicy: "https://opengrind.org/privacy#push-opengrind-org",
		};
		invoke.mockResolvedValue(server);
		const module = await freshModule();

		expect(await module.pushServer()).toEqual(server);
		expect(invoke).toHaveBeenCalledWith("push_server");
	});

	it("reads a self-hosted server without a privacy policy", async () => {
		const server = {
			host: "push.example.net",
			official: false,
			privacyPolicy: null,
		};
		invoke.mockResolvedValue(server);
		const module = await freshModule();

		expect(await module.pushServer()).toEqual(server);
	});

	it("refuses a server answer without a host", async () => {
		invoke.mockResolvedValue({
			host: "",
			official: true,
			privacyPolicy: "x",
		});
		const module = await freshModule();

		await expect(module.pushServer()).rejects.toThrow();
	});

	it("reads the pairing status, and a missing one as unpaired", async () => {
		const module = await freshModule();

		expect(await module.relayStatus()).toEqual({
			paired: false,
			broken: null,
			stopped: null,
		});
		invoke.mockResolvedValue({ paired: true, broken: "endpoint-changed" });
		expect(await module.relayStatus()).toEqual({
			paired: true,
			broken: "endpoint-changed",
			stopped: null,
		});
		expect(invoke).toHaveBeenCalledWith("push_relay_status");
	});

	it.each(["unverified", "outdated"] as const)(
		"maintains the pairing through Android and reads why it stopped (%s)",
		async (stopped) => {
			invoke.mockResolvedValue({
				paired: false,
				broken: "record-gone",
				stopped,
			});
			const module = await freshModule();

			expect(await module.maintainRelay()).toEqual({
				paired: false,
				broken: "record-gone",
				stopped,
			});
			expect(invoke).toHaveBeenCalledWith("push_relay_maintain");
		},
	);

	it("refuses a stop reason Open Grind does not know", async () => {
		invoke.mockResolvedValue({
			paired: false,
			broken: null,
			stopped: "bored",
		});
		const module = await freshModule();

		await expect(module.maintainRelay()).rejects.toThrow();
	});

	it("refuses a break reason Open Grind does not know", async () => {
		invoke.mockResolvedValue({ paired: true, broken: "gone-fishing" });
		const module = await freshModule();

		await expect(module.relayStatus()).rejects.toThrow();
	});
});

describe("the Fast Mode sources each platform offers", () => {
	it("offers the add-on and fcm-relay on Android", async () => {
		const module = await freshModule();

		expect(module.fastModeOptions()).toEqual(["addon", "relay"]);
	});

	it.each(["linux", "macos", "windows"] as const)(
		"offers none on %s for now",
		async (platform) => {
			runningOn(platform);
			const module = await freshModule();

			expect(module.fastModeOptions()).toEqual([]);
		},
	);

	it("offers Open Grind's server on an iOS build that delivers directly", async () => {
		runningOn("ios");
		invoke.mockResolvedValue("direct");
		const module = await freshModule();
		await (await import("./ios-delivery.svelte")).hydrateIosDelivery();

		expect(invoke).toHaveBeenCalledWith("push_ios_delivery");
		expect(module.fastModeOptions()).toEqual(["relay"]);
		expect(module.pushAvailableHere()).toBe(true);
	});

	it.each([
		["helper", true],
		["direct", false],
		[null, false],
		["sideways", false],
	])(
		"watches for taps in the helper on an iOS build whose delivery is %s: %s",
		async (answer, watches) => {
			runningOn("ios");
			invoke.mockResolvedValue(answer);
			await freshModule();
			const iosDelivery = await import("./ios-delivery.svelte");
			await iosDelivery.hydrateIosDelivery();

			expect(iosDelivery.deliversThroughHelperOnIos()).toBe(watches);
		},
	);

	it.each(["helper", null, "sideways"])(
		"offers nothing on an iOS build whose delivery is %s",
		async (answer) => {
			runningOn("ios");
			invoke.mockResolvedValue(answer);
			const module = await freshModule();
			await (await import("./ios-delivery.svelte")).hydrateIosDelivery();

			expect(module.fastModeOptions()).toEqual([]);
			expect(module.pushAvailableHere()).toBe(false);
		},
	);

	it("never asks for an iOS delivery off iOS", async () => {
		const module = await freshModule();
		await (await import("./ios-delivery.svelte")).hydrateIosDelivery();

		expect(invoke).not.toHaveBeenCalledWith("push_ios_delivery");
		expect(module.fastModeOptions()).toEqual(["addon", "relay"]);
	});
});

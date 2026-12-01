import { beforeEach, describe, expect, it, vi } from "vitest";

import {
	account,
	nativeMode,
	order,
	preferences,
	push,
	recordOrder,
	resetPushMocks,
	token,
	unpaired,
} from "./push-test-helpers";

vi.mock("./index", () => push);
vi.mock("#lib/api/settings/account.ts", () => account);
vi.mock("#lib/app-data/preferences.svelte.ts", () => preferences);

beforeEach(() => {
	resetPushMocks();
	nativeMode("fast");
	vi.spyOn(console, "error").mockImplementation(() => undefined);
});

async function freshModule() {
	vi.resetModules();
	return await import("./teardown");
}

describe("forgetting the Grindr registration", () => {
	it("unregisters the add-on token when the add-on delivers Fast Mode", async () => {
		const module = await freshModule();

		await module.forgetPushRegistration();

		expect(account.unregisterPushToken).toHaveBeenCalledWith(token.token);
		expect(push.unregisterRelay).not.toHaveBeenCalled();
	});

	it("deletes the push server token at Grindr and then forgets the pairing", async () => {
		push.currentFastSource.mockResolvedValue("relay");
		recordOrder();
		const module = await freshModule();

		await module.forgetPushRegistration();

		expect(order).toEqual(["unregisterRelay", "forgetRelay"]);
		expect(push.mintPushToken).not.toHaveBeenCalled();
	});

	it("still forgets the pairing when the push server token cannot be deleted at Grindr", async () => {
		push.currentFastSource.mockResolvedValue("relay");
		push.unregisterRelay.mockRejectedValue(new Error("offline"));
		const module = await freshModule();

		await expect(module.forgetPushRegistration()).resolves.toBeUndefined();
		expect(push.forgetRelay).toHaveBeenCalledOnce();
	});

	it("forgets a pairing that never became the Fast Mode source", async () => {
		push.currentFastSource.mockResolvedValue(null);
		recordOrder();
		const module = await freshModule();

		await module.forgetPushRegistration();

		expect(order).toEqual(["unregisterRelay", "forgetRelay"]);
	});

	it("touches no push server state without a pairing", async () => {
		push.currentFastSource.mockResolvedValue(null);
		push.relayStatus.mockResolvedValue(unpaired);
		const module = await freshModule();

		await module.forgetPushRegistration();

		expect(push.unregisterRelay).not.toHaveBeenCalled();
		expect(push.forgetRelay).not.toHaveBeenCalled();
	});

	it("leaves the add-on token alone in Slow Mode", async () => {
		nativeMode("slow");
		const module = await freshModule();

		await module.forgetPushRegistration();

		expect(push.mintPushToken).not.toHaveBeenCalled();
		expect(account.unregisterPushToken).not.toHaveBeenCalled();
	});

	it("forgets the push server pairing in Slow Mode too", async () => {
		nativeMode("slow");
		push.currentFastSource.mockResolvedValue("relay");
		recordOrder();
		const module = await freshModule();

		await module.forgetPushRegistration();

		expect(order).toEqual(["unregisterRelay", "forgetRelay"]);
		expect(push.mintPushToken).not.toHaveBeenCalled();
	});

	it("touches only a pairing Android confirms when it cannot say which source is set", async () => {
		push.currentFastSource.mockRejectedValue(new Error("ipc"));
		push.relayStatus.mockResolvedValue(unpaired);
		const module = await freshModule();

		await module.forgetPushRegistration();

		expect(push.mintPushToken).not.toHaveBeenCalled();
		expect(push.unregisterRelay).not.toHaveBeenCalled();
		expect(push.forgetRelay).not.toHaveBeenCalled();
	});

	it("withdraws consent by stopping notifications, then deleting the token at Grindr, then forgetting the pairing", async () => {
		push.currentFastSource.mockResolvedValue("relay");
		recordOrder();
		const module = await freshModule();

		await module.stopNotifications();

		expect(order).toEqual([
			"disarm",
			"unregisterRelay",
			"forgetRelay",
			"delete",
		]);
		expect(preferences.stored.notificationsEnabled).toBe(false);
	});
});

import { beforeEach, describe, expect, it, vi } from "vitest";

import { signOutIfSessionLost } from "#lib/api/session-lost.ts";

const { page, handoff, callMethodMock, signOutMock } = vi.hoisted(() => ({
	page: { route: { id: "/(protected)/chat" } },
	handoff: { phase: "idle" },
	callMethodMock: vi.fn(),
	signOutMock: vi.fn(),
}));

vi.mock("$app/state", () => ({ page }));
vi.mock("#lib/api/methods.ts", () => ({ callMethod: callMethodMock }));
vi.mock("#lib/api/sign-out.ts", () => ({ signOut: signOutMock }));
vi.mock("#lib/api/google-handoff-state.svelte.ts", () => ({
	googleHandoffState: handoff,
}));

describe("signOutIfSessionLost", () => {
	beforeEach(() => {
		page.route.id = "/(protected)/chat";
		handoff.phase = "idle";
		callMethodMock
			.mockReset()
			.mockResolvedValue({
				profileId: null,
				expiresAt: null,
				stale: false,
			});
		signOutMock.mockReset().mockResolvedValue(undefined);
	});

	it("signs out when the app is open and the backend has no session", async () => {
		await signOutIfSessionLost();

		expect(callMethodMock).toHaveBeenCalledWith("current_session");
		expect(signOutMock).toHaveBeenCalledOnce();
		expect(signOutMock).toHaveBeenCalledWith({
			endedSessionOf: { profileId: null },
		});
	});

	it("leaves an account switch to finish its own sign-out", async () => {
		handoff.phase = "switchingAccount";

		await signOutIfSessionLost();

		expect(signOutMock).not.toHaveBeenCalled();
	});

	it("leaves the signed-out screens alone", async () => {
		page.route.id = "/auth/sign-in";

		await signOutIfSessionLost();

		expect(callMethodMock).not.toHaveBeenCalled();
		expect(signOutMock).not.toHaveBeenCalled();
	});

	it("keeps the session when the backend still has one", async () => {
		callMethodMock.mockResolvedValue({
			profileId: 123,
			expiresAt: null,
			stale: false,
		});

		await signOutIfSessionLost();

		expect(signOutMock).not.toHaveBeenCalled();
	});

	it("signs out once for a burst of failed requests", async () => {
		await Promise.all([
			signOutIfSessionLost(),
			signOutIfSessionLost(),
			signOutIfSessionLost(),
		]);

		expect(signOutMock).toHaveBeenCalledOnce();
	});

	it("retries after a failed sign-out", async () => {
		signOutMock.mockRejectedValueOnce(new Error("keyring locked"));

		await expect(signOutIfSessionLost()).rejects.toThrow("keyring locked");
		await signOutIfSessionLost();

		expect(signOutMock).toHaveBeenCalledTimes(2);
	});
});

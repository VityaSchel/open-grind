import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const order: string[] = [];

const { goto, callMethod, caches, preferences, markers, push, events, clock } =
	vi.hoisted(() => ({
		goto: vi.fn(() => Promise.resolve()),
		callMethod:
			vi.fn<(method: string, args?: unknown) => Promise<unknown>>(),
		caches: { clearAccountCaches: vi.fn() },
		preferences: {
			clearAccountPreferences: vi.fn(() => Promise.resolve()),
		},
		markers: { clearStored: vi.fn() },
		push: {
			pushAvailableHere: vi.fn(() => true),
			fastModeOptions: vi.fn((): string[] => ["addon", "relay"]),
			fcmServiceInstalled: vi.fn(() => Promise.resolve(false)),
			deletePushToken: vi.fn(() => Promise.resolve()),
			dropRelayOrphans: vi.fn(() => Promise.resolve()),
			forgetRelay: vi.fn(() => Promise.resolve()),
			setNotificationsEnabled: vi.fn(() => Promise.resolve()),
		},
		events: {
			listen: vi.fn<
				(
					event: string,
					handler: (event: { payload: unknown }) => void,
				) => Promise<() => void>
			>(() => Promise.resolve(() => {})),
		},
		clock: { now: 0 },
	}));

vi.mock("$app/navigation", () => ({ goto }));
vi.mock("#lib/api/methods.ts", () => ({ callMethod }));
vi.mock("#lib/api/account-caches.ts", () => caches);
vi.mock("#lib/app-data/preferences.svelte.ts", () => preferences);
vi.mock("#lib/chat/inbox-last-viewed.svelte.ts", () => ({
	inboxLastViewed: markers,
}));
vi.mock("#lib/interest/taps-last-viewed.ts", () => ({
	tapsLastViewed: markers,
}));
vi.mock("#lib/push/index.ts", () => push);
vi.mock("@tauri-apps/api/event", () => events);
vi.mock("#lib/util/clock.ts", () => ({ now: () => clock.now }));

async function freshModule() {
	vi.resetModules();
	return await import("./sign-out");
}

let sessionAfterSignOut: () => Promise<unknown>;

beforeEach(() => {
	vi.clearAllMocks();
	order.length = 0;
	sessionAfterSignOut = () => Promise.resolve({ profileId: null });
	push.dropRelayOrphans.mockResolvedValue(undefined);
	push.forgetRelay.mockResolvedValue(undefined);
	push.setNotificationsEnabled.mockResolvedValue(undefined);
	push.pushAvailableHere.mockReturnValue(true);
	push.fastModeOptions.mockReturnValue(["addon", "relay"]);
	push.fcmServiceInstalled.mockResolvedValue(false);
	clock.now = 0;
	callMethod.mockImplementation((method) => {
		if (method === "current_session") return sessionAfterSignOut();
		order.push(method);
		return Promise.resolve(method === "sign_out" ? true : null);
	});
	push.deletePushToken.mockImplementation(() => {
		order.push("delete");
		return Promise.resolve();
	});
	vi.spyOn(console, "error").mockImplementation(() => undefined);
});

afterEach(() => {
	vi.unstubAllGlobals();
});

describe("signing out", () => {
	it("lets registered releases run while the session is still usable", async () => {
		const module = await freshModule();
		module.onSignOut(() => {
			order.push("release");
			return Promise.resolve();
		});

		await module.signOut();

		expect(order).toEqual(["release", "sign_out"]);
	});

	it("signs out anyway when a release fails", async () => {
		const module = await freshModule();
		module.onSignOut(() => Promise.reject(new Error("no add-on")));

		await module.signOut();

		expect(callMethod).toHaveBeenCalledWith("sign_out");
		expect(goto).toHaveBeenCalledWith("/auth/sign-in");
	});

	it("signs out anyway when a release throws before it returns a promise", async () => {
		const module = await freshModule();
		module.onSignOut(() => {
			throw new Error("sync");
		});

		await module.signOut();

		expect(callMethod).toHaveBeenCalledWith("sign_out");
	});

	it("forgets the registration before it deletes the firebase token", async () => {
		push.fcmServiceInstalled.mockResolvedValue(true);
		const module = await freshModule();
		module.onSignOut(() => {
			order.push("forget");
			return Promise.resolve();
		});

		await module.signOut();

		expect(order).toEqual(["forget", "sign_out", "delete"]);
	});

	it("clears the account even when every push call fails", async () => {
		push.fcmServiceInstalled.mockResolvedValue(true);
		push.setNotificationsEnabled.mockRejectedValueOnce(new Error("ipc"));
		push.deletePushToken.mockRejectedValueOnce(new Error("ipc"));
		const module = await freshModule();

		await module.clearAccountState();

		expect(preferences.clearAccountPreferences).toHaveBeenCalled();
	});

	it("runs every release once, however often it was registered", async () => {
		const module = await freshModule();
		const release = vi.fn(() => Promise.resolve());
		module.onSignOut(release);
		module.onSignOut(release);

		await module.signOut();

		expect(release).toHaveBeenCalledOnce();
	});

	it("stops notifications for this account even in slow mode", async () => {
		const module = await freshModule();

		await module.clearAccountState();

		expect(push.setNotificationsEnabled).toHaveBeenCalledWith(false);
	});

	it("drops the firebase token wherever the add-on is installed, in either mode", async () => {
		const module = await freshModule();

		await module.clearAccountState();
		expect(push.deletePushToken).not.toHaveBeenCalled();

		push.fcmServiceInstalled.mockResolvedValue(true);
		await module.clearAccountState();
		expect(push.deletePushToken).toHaveBeenCalled();
	});

	it("forgets the fcm-relay pairing whatever the mode or add-on", async () => {
		const module = await freshModule();

		await module.clearAccountState();

		expect(push.forgetRelay).toHaveBeenCalledOnce();
	});

	it("drops the leftover fcm-relay tokens after it forgets the pairing", async () => {
		push.forgetRelay.mockImplementation(() => {
			order.push("forgetRelay");
			return Promise.resolve();
		});
		push.dropRelayOrphans.mockImplementation(() => {
			order.push("dropRelayOrphans");
			return Promise.resolve();
		});
		const module = await freshModule();

		await module.clearAccountState();

		expect(order).toEqual(["forgetRelay", "dropRelayOrphans"]);
	});

	it("drops the leftover fcm-relay tokens even when the pairing cannot be forgotten", async () => {
		push.forgetRelay.mockRejectedValueOnce(new Error("ipc"));
		const module = await freshModule();

		await module.clearAccountState();

		expect(push.dropRelayOrphans).toHaveBeenCalledOnce();
	});

	it("drops the leftover tokens after signing out offline", async () => {
		const module = await freshModule();
		module.onSignOut(() => Promise.reject(new Error("offline")));

		await module.signOut();

		expect(push.dropRelayOrphans).toHaveBeenCalledOnce();
		expect(preferences.clearAccountPreferences).toHaveBeenCalled();
	});

	it("keeps the leftover tokens for the cleanup job while a session remains", async () => {
		callMethod.mockImplementation((method) =>
			method === "current_session"
				? Promise.resolve({ profileId: 101 })
				: Promise.reject(new Error("no client")),
		);
		const module = await freshModule();

		await module.signOut();

		expect(push.forgetRelay).toHaveBeenCalledOnce();
		expect(push.dropRelayOrphans).not.toHaveBeenCalled();
		expect(preferences.clearAccountPreferences).toHaveBeenCalled();
	});

	it("keeps the leftover tokens when it cannot tell whether a session remains", async () => {
		sessionAfterSignOut = () => Promise.reject(new Error("ipc"));
		const module = await freshModule();

		await module.signOut();

		expect(push.dropRelayOrphans).not.toHaveBeenCalled();
		expect(preferences.clearAccountPreferences).toHaveBeenCalled();
	});

	it("drops the leftover tokens before another account can sign in", async () => {
		const module = await freshModule();
		push.dropRelayOrphans.mockImplementation(() => {
			order.push("dropRelayOrphans");
			return Promise.resolve();
		});

		await module.signOut({ destination: "/auth/sign-in/google" });
		order.push("second account");

		expect(order).toEqual([
			"sign_out",
			"dropRelayOrphans",
			"second account",
		]);
	});

	it("clears the account even when the leftover fcm-relay tokens cannot be dropped", async () => {
		push.dropRelayOrphans.mockRejectedValueOnce(new Error("ipc"));
		push.fcmServiceInstalled.mockResolvedValue(true);
		const module = await freshModule();

		await module.clearAccountState();

		expect(push.deletePushToken).toHaveBeenCalled();
		expect(preferences.clearAccountPreferences).toHaveBeenCalled();
	});

	it("clears the account even when the fcm-relay pairing cannot be forgotten", async () => {
		push.forgetRelay.mockRejectedValueOnce(new Error("ipc"));
		push.fcmServiceInstalled.mockResolvedValue(true);
		const module = await freshModule();

		await module.clearAccountState();

		expect(push.deletePushToken).toHaveBeenCalled();
		expect(preferences.clearAccountPreferences).toHaveBeenCalled();
	});

	it("leaves fcm-relay alone where Fast Mode cannot use it", async () => {
		push.fastModeOptions.mockReturnValue([]);
		const module = await freshModule();

		await module.clearAccountState();

		expect(push.forgetRelay).not.toHaveBeenCalled();
		expect(push.dropRelayOrphans).not.toHaveBeenCalled();
		expect(push.setNotificationsEnabled).toHaveBeenCalledWith(false);
	});

	it("makes no push calls where push is unavailable", async () => {
		push.pushAvailableHere.mockReturnValue(false);
		push.fcmServiceInstalled.mockResolvedValue(true);
		const module = await freshModule();

		await module.clearAccountState();

		expect(push.setNotificationsEnabled).not.toHaveBeenCalled();
		expect(push.fcmServiceInstalled).not.toHaveBeenCalled();
		expect(push.deletePushToken).not.toHaveBeenCalled();
		expect(push.forgetRelay).not.toHaveBeenCalled();
		expect(push.dropRelayOrphans).not.toHaveBeenCalled();
		expect(console.error).not.toHaveBeenCalled();
		expect(preferences.clearAccountPreferences).toHaveBeenCalled();
	});

	it("leaves this device's push alone when signing out of the demo", async () => {
		vi.stubGlobal("__DEMO__", true);
		push.fcmServiceInstalled.mockResolvedValue(true);
		const module = await freshModule();

		await module.clearAccountState();

		expect(push.setNotificationsEnabled).not.toHaveBeenCalled();
		expect(push.deletePushToken).not.toHaveBeenCalled();
		expect(push.forgetRelay).not.toHaveBeenCalled();
		expect(push.dropRelayOrphans).not.toHaveBeenCalled();
		expect(preferences.clearAccountPreferences).toHaveBeenCalled();
	});
});

describe("whose session a sign-out ends", () => {
	async function lastSaw(profileId: number | null) {
		sessionAfterSignOut = () => Promise.resolve({ profileId });
		const module = await freshModule();
		const { signedInProfileId } = await import("./current-session");
		await signedInProfileId();
		return module;
	}

	function signedInAs(profileId: number | null) {
		sessionAfterSignOut = () => Promise.resolve({ profileId });
	}

	function expectNothingCleared() {
		expect(goto).not.toHaveBeenCalled();
		expect(caches.clearAccountCaches).not.toHaveBeenCalled();
		expect(markers.clearStored).not.toHaveBeenCalled();
		expect(push.setNotificationsEnabled).not.toHaveBeenCalled();
		expect(preferences.clearAccountPreferences).not.toHaveBeenCalled();
	}

	it.each([
		{ seen: 101, current: 101 },
		{ seen: null, current: 101 },
		{ seen: 101, current: 202 },
	])(
		"ends and clears whatever session is current when the user asks, after seeing $seen with $current signed in",
		async ({ seen, current }) => {
			const module = await lastSaw(seen);
			signedInAs(current);
			const release = vi.fn(() => Promise.resolve());
			module.onSignOut(release);

			await module.signOut();

			expect(release).toHaveBeenCalledOnce();
			expect(callMethod).toHaveBeenCalledWith("sign_out");
			expect(goto).toHaveBeenCalledWith("/auth/sign-in");
			expect(caches.clearAccountCaches).toHaveBeenCalledOnce();
			expect(preferences.clearAccountPreferences).toHaveBeenCalledOnce();
		},
	);

	it("names the account whose session ended", async () => {
		const module = await lastSaw(101);
		signedInAs(null);

		await module.signOut({ endedSessionOf: { profileId: 101 } });

		expect(callMethod).toHaveBeenCalledWith("sign_out", {
			ifSignedInAs: { profileId: 101 },
		});
		expect(preferences.clearAccountPreferences).toHaveBeenCalledOnce();
	});

	it("touches nothing when the session ended for an account another one has replaced", async () => {
		const module = await lastSaw(202);
		signedInAs(202);
		const release = vi.fn(() => Promise.resolve());
		module.onSignOut(release);

		await module.signOut({ endedSessionOf: { profileId: 101 } });

		expect(release).not.toHaveBeenCalled();
		expect(order).not.toContain("sign_out");
		expectNothingCleared();
	});

	it("leaves the other account's state alone when the native side kept its session", async () => {
		const module = await lastSaw(101);
		signedInAs(null);
		callMethod.mockImplementation((method) => {
			if (method === "current_session") return sessionAfterSignOut();
			order.push(method);
			return Promise.resolve(method === "sign_out" ? false : null);
		});

		await module.signOut({ endedSessionOf: { profileId: 101 } });

		expect(order).toEqual(["sign_out"]);
		expectNothingCleared();
	});
});

describe("a sign-in over a hidden session", () => {
	async function watching() {
		const module = await freshModule();
		await module.startHiddenAccountWatch();
		const [event, handler] = events.listen.mock.lastCall ?? [];
		expect(event).toBe("auth:release-hidden-account");
		if (!handler) throw new Error("no hidden account watch");
		const ask = async (payload: unknown) => {
			handler({ payload });
			await vi.waitFor(() =>
				expect(callMethod).toHaveBeenCalledWith(
					"hidden_account_released",
					expect.anything(),
				),
			);
		};
		return { module, ask, handler };
	}

	it("releases the account while its session works and clears it only after", async () => {
		const { module, ask } = await watching();
		module.onSignOut(() => {
			order.push("release");
			return Promise.resolve();
		});

		await ask({ id: 1, phase: "release", remainingMs: 20_000 });
		expect(order).toEqual(["release", "hidden_account_released"]);
		expect(caches.clearAccountCaches).not.toHaveBeenCalled();
		expect(preferences.clearAccountPreferences).not.toHaveBeenCalled();

		order.length = 0;
		callMethod.mockClear();
		await ask({ id: 2, phase: "clear", remainingMs: 20_000 });
		expect(order).toEqual(["hidden_account_released"]);
		expect(caches.clearAccountCaches).toHaveBeenCalledOnce();
		expect(markers.clearStored).toHaveBeenCalled();
		expect(push.setNotificationsEnabled).toHaveBeenCalledWith(false);
		expect(push.dropRelayOrphans).toHaveBeenCalledOnce();
		expect(preferences.clearAccountPreferences).toHaveBeenCalledOnce();
		expect(goto).not.toHaveBeenCalled();
	});

	it("answers each request with its own id", async () => {
		const { ask } = await watching();

		await ask({ id: 7, phase: "release", remainingMs: 20_000 });

		expect(callMethod).toHaveBeenCalledWith("hidden_account_released", {
			id: 7,
		});
	});

	it("answers even when every release fails", async () => {
		const { module, ask } = await watching();
		module.onSignOut(() => Promise.reject(new Error("offline")));
		module.onSignOut(() => {
			throw new Error("no add-on");
		});

		await ask({ id: 1, phase: "release", remainingMs: 20_000 });
	});

	it("starts no release once the time the sign-in waits for is over", async () => {
		const { module, ask } = await watching();
		const late = vi.fn(() => Promise.resolve());
		module.onSignOut(() => {
			clock.now += 20_000;
			return Promise.resolve();
		});
		module.onSignOut(late);

		await ask({ id: 1, phase: "release", remainingMs: 20_000 });

		expect(late).not.toHaveBeenCalled();
	});

	it("leaves the preferences alone when the time ran out while push stopped", async () => {
		push.setNotificationsEnabled.mockImplementation(() => {
			clock.now += 5_000;
			return Promise.resolve();
		});
		const { ask } = await watching();

		await ask({ id: 1, phase: "clear", remainingMs: 5_000 });

		expect(caches.clearAccountCaches).toHaveBeenCalledOnce();
		expect(preferences.clearAccountPreferences).not.toHaveBeenCalled();
	});

	it("clears the preferences before it waits for the firebase token", async () => {
		push.fcmServiceInstalled.mockResolvedValue(true);
		push.deletePushToken.mockImplementation(() => {
			clock.now += 20_000;
			return Promise.resolve();
		});
		const { ask } = await watching();

		await ask({ id: 1, phase: "clear", remainingMs: 5_000 });

		expect(push.deletePushToken).toHaveBeenCalledOnce();
		expect(preferences.clearAccountPreferences).toHaveBeenCalledOnce();
	});

	it("leaves the firebase token alone when the time ran out while the preferences cleared", async () => {
		push.fcmServiceInstalled.mockResolvedValue(true);
		preferences.clearAccountPreferences.mockImplementationOnce(() => {
			clock.now += 5_000;
			return Promise.resolve();
		});
		const { ask } = await watching();

		await ask({ id: 1, phase: "clear", remainingMs: 5_000 });

		expect(push.deletePushToken).not.toHaveBeenCalled();
	});

	it("stops no push when the clearing starts with no time left", async () => {
		const { ask } = await watching();

		await ask({ id: 1, phase: "clear", remainingMs: 0 });

		expect(push.setNotificationsEnabled).not.toHaveBeenCalled();
		expect(preferences.clearAccountPreferences).not.toHaveBeenCalled();
	});

	it("ignores a request it cannot read", async () => {
		const { handler } = await watching();

		handler({ payload: { id: "one", phase: "release" } });
		await Promise.resolve();

		expect(callMethod).not.toHaveBeenCalled();
		expect(console.error).toHaveBeenCalled();
	});

	it("watches for nothing in the demo", async () => {
		vi.stubGlobal("__DEMO__", true);
		const module = await freshModule();

		await module.startHiddenAccountWatch();

		expect(events.listen).not.toHaveBeenCalled();
	});
});

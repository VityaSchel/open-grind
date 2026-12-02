// @vitest-environment jsdom

import {
	cleanup,
	fireEvent,
	render,
	screen,
	within,
} from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { requestBlockedAlertState } from "#lib/api/request-blocked-state.svelte.ts";
import { sessionErrorState } from "#lib/api/session-error-state.svelte.ts";
import { sessionRecovery } from "#lib/api/session-recovery.svelte.ts";
import { PSEUDO_MESSAGE } from "#lib/i18n/fixtures/pseudo-message.ts";
import { setLocale, SOURCE_LOCALE } from "#lib/i18n/index.ts";
import { backGestureEventHandlers } from "#lib/platform/back-gesture-event.svelte.ts";
import SessionErrorAlert from "./SessionErrorAlert.svelte";

const {
	callMethodMock,
	signOutMock,
	tauriListeners,
	wsConnectedHandlers,
	toastErrorMock,
	toastSuccessMock,
	toastDismissMock,
	writeTextMock,
} = vi.hoisted(() => ({
	callMethodMock: vi.fn(),
	signOutMock: vi.fn(),
	tauriListeners: new Map<string, (event: { payload: unknown }) => void>(),
	wsConnectedHandlers: [] as (() => void)[],
	toastErrorMock: vi.fn(),
	toastSuccessMock: vi.fn(),
	toastDismissMock: vi.fn(),
	writeTextMock: vi.fn(),
}));

vi.mock("@tauri-apps/api/event", () => ({
	listen: (name: string, handler: (event: { payload: unknown }) => void) => {
		tauriListeners.set(name, handler);
		return Promise.resolve(() => tauriListeners.delete(name));
	},
}));
vi.mock("#lib/ws.svelte.ts", () => ({
	ws: {
		onConnected: (handler: () => void) => {
			wsConnectedHandlers.push(handler);
			return Promise.resolve(() => {});
		},
	},
}));
vi.mock("#lib/api/sign-out.ts", () => ({ signOut: signOutMock }));
vi.mock("@tauri-apps/plugin-clipboard-manager", () => ({
	writeText: writeTextMock,
}));
vi.mock("#lib/api/methods.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/methods.ts")>()),
	callMethod: callMethodMock,
}));
vi.mock("svelte-sonner", () => ({
	toast: {
		error: toastErrorMock,
		success: toastSuccessMock,
		dismiss: toastDismissMock,
		getActiveToasts: () => [],
	},
}));

function emit(event: string, payload: unknown) {
	tauriListeners.get(event)?.({ payload });
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

const button = (name: string) => screen.getByRole("button", { name });

function hang(mock: typeof callMethodMock) {
	const { promise, resolve } = Promise.withResolvers<void>();
	mock.mockReturnValueOnce(promise);
	return resolve;
}

describe("SessionErrorAlert", () => {
	beforeEach(() => {
		callMethodMock
			.mockReset()
			.mockResolvedValue({ profileId: 1, expiresAt: 0, stale: true });
		signOutMock.mockReset().mockResolvedValue(undefined);
		toastErrorMock.mockReset();
		toastSuccessMock.mockReset();
		writeTextMock.mockReset().mockResolvedValue(undefined);
		tauriListeners.clear();
		wsConnectedHandlers.length = 0;
		sessionRecovery.recover();
		Object.defineProperty(document, "visibilityState", {
			value: "visible",
			configurable: true,
		});
		sessionErrorState.open = true;
		sessionErrorState.message = "connection reset";
		requestBlockedAlertState.open = false;
		requestBlockedAlertState.disable = false;
	});

	afterEach(async () => {
		cleanup();
		requestBlockedAlertState.open = false;
		requestBlockedAlertState.disable = false;
		await setLocale({ locale: SOURCE_LOCALE });
	});

	it("takes the dialog back down when the session recovers on its own", () => {
		render(SessionErrorAlert);
		expect(sessionErrorState.open).toBe(true);

		emit("auth:session-ok", null);

		expect(sessionErrorState.open).toBe(false);
		expect(signOutMock).not.toHaveBeenCalled();
	});

	it("takes the dialog back down once the websocket reconnects", () => {
		render(SessionErrorAlert);

		for (const handler of wsConnectedHandlers) handler();

		expect(sessionErrorState.open).toBe(false);
	});

	it("reports how many attempts were made before giving up", async () => {
		sessionErrorState.open = false;
		render(SessionErrorAlert);

		emit("auth:session-error", {
			message: "connection reset",
			unauthorized: false,
			kind: "Api",
			attempts: 3,
			transient: true,
		});
		await settle();

		expect(
			screen.getByText("connection reset (after 3 attempts)"),
		).toBeTruthy();
	});

	it("says attempt in the singular", async () => {
		sessionErrorState.open = false;
		render(SessionErrorAlert);

		emit("auth:session-error", {
			message: "connection reset",
			unauthorized: false,
			kind: "Api",
			attempts: 1,
			transient: true,
		});
		await settle();

		expect(
			screen.getByText("connection reset (after 1 attempt)"),
		).toBeTruthy();
	});

	it("can be dismissed", async () => {
		render(SessionErrorAlert);

		await fireEvent.click(button("Dismiss"));

		expect(sessionErrorState.open).toBe(false);
	});

	it("signs out on a session the server revoked", async () => {
		sessionErrorState.open = false;
		render(SessionErrorAlert);

		emit("auth:session-error", {
			message: "Session expired",
			unauthorized: true,
			kind: "Unauthorized",
			attempts: 0,
		});
		await settle();

		expect(signOutMock).toHaveBeenCalledOnce();
		expect(signOutMock).toHaveBeenCalledWith({
			endedSessionOf: { profileId: null },
		});
		expect(sessionErrorState.open).toBe(false);
	});

	it("signs out only the account whose session the server revoked", async () => {
		sessionErrorState.open = false;
		render(SessionErrorAlert);

		emit("auth:session-error", {
			message: "Session expired",
			unauthorized: true,
			kind: "Unauthorized",
			attempts: 0,
			profileId: 101,
		});
		await settle();

		expect(signOutMock).toHaveBeenCalledWith({
			endedSessionOf: { profileId: 101 },
		});
	});

	it("does not raise a dialog for an unreachable network", async () => {
		sessionErrorState.open = false;
		render(SessionErrorAlert);

		emit("auth:session-error", {
			message: "connection reset",
			unauthorized: false,
			kind: "Http",
			attempts: 3,
		});
		await settle();

		expect(sessionErrorState.open).toBe(false);
		expect(toastErrorMock).toHaveBeenCalled();
	});

	it("raises a dialog for a refresh Grindr itself refused", async () => {
		sessionErrorState.open = false;
		render(SessionErrorAlert);

		emit("auth:session-error", {
			message: "Could not refresh the session",
			unauthorized: false,
			kind: "SessionStale",
			attempts: 3,
			transient: true,
		});
		await settle();

		expect(sessionErrorState.open).toBe(true);
		expect(screen.getByText("Grindr refused your session")).toBeTruthy();
		expect(toastErrorMock).not.toHaveBeenCalled();
	});

	it("retitles an open dialog when Grindr then rate limits the refresh", async () => {
		sessionErrorState.open = false;
		render(SessionErrorAlert);

		emit("auth:session-error", {
			message: "Could not refresh the session",
			unauthorized: false,
			kind: "SessionStale",
			attempts: 3,
			transient: false,
		});
		emit("auth:session-error", {
			message: "Too many requests",
			unauthorized: false,
			kind: "RateLimited",
			attempts: 3,
			transient: false,
		});
		await settle();

		expect(sessionErrorState.open).toBe(true);
		expect(
			screen
				.getByRole("alertdialog")
				.querySelector('[data-slot="alert-dialog-title"]')
				?.textContent.trim(),
		).toBe("Too many requests");
	});

	it("closes on a refresh that succeeds", async () => {
		callMethodMock.mockResolvedValue({ profileId: 1, restriction: null });
		render(SessionErrorAlert);

		await fireEvent.click(button("Try again"));

		expect(signOutMock).not.toHaveBeenCalled();
		expect(sessionErrorState.open).toBe(false);
	});

	it("signs out instead of retrying forever once the session is gone", async () => {
		callMethodMock.mockRejectedValue({ kind: "NotSignedIn" });
		render(SessionErrorAlert);

		await fireEvent.click(button("Try again"));

		expect(signOutMock).toHaveBeenCalledOnce();
		expect(signOutMock).toHaveBeenCalledWith();
		expect(sessionErrorState.open).toBe(false);
	});

	it("signs out whichever account is signed in when the user asks", async () => {
		render(SessionErrorAlert);

		await fireEvent.click(button("Sign out"));

		expect(signOutMock).toHaveBeenCalledOnce();
		expect(signOutMock).toHaveBeenCalledWith();
	});

	it("shows a bounded excerpt of a huge error but copies all of it", async () => {
		sessionErrorState.message = "x".repeat(2400);
		render(SessionErrorAlert);

		await fireEvent.click(button("Copy error details"));

		expect(
			screen.getByText(`${"x".repeat(200)}…<+2200 chars>`),
		).toBeTruthy();
		await vi.waitFor(() => {
			expect(writeTextMock).toHaveBeenCalledWith("x".repeat(2400));
		});
	});

	it("redacts the error it copies without asking first", async () => {
		sessionErrorState.message =
			"Refresh failed for me@example.com: POST https://grindr.mobi/v3/sessions/eyJhbGciOiJIUzI1NiJ9?token=Zm9vYmFy returned 401";
		render(SessionErrorAlert);

		await fireEvent.click(button("Copy error details"));

		await vi.waitFor(() => {
			expect(writeTextMock).toHaveBeenCalledExactlyOnceWith(
				"Refresh failed for <email>: POST https://grindr.mobi/v3/sessions/{id}?token={string:8} returned 401",
			);
		});
		expect(toastSuccessMock).toHaveBeenCalledExactlyOnceWith(
			"Copied to clipboard",
		);
	});

	it("reports a copy the clipboard refuses instead of claiming it copied", async () => {
		writeTextMock.mockRejectedValue(new Error("no clipboard"));
		vi.spyOn(console, "error").mockImplementation(() => {});
		render(SessionErrorAlert);

		await fireEvent.click(
			screen.getByRole("button", { name: "Copy error details" }),
		);

		await vi.waitFor(() => {
			expect(toastErrorMock).toHaveBeenCalledExactlyOnceWith(
				"Couldn’t copy to clipboard",
			);
		});
		expect(writeTextMock).toHaveBeenCalledExactlyOnceWith(
			"connection reset",
		);
		expect(toastSuccessMock).not.toHaveBeenCalled();
		expect(sessionErrorState.open).toBe(true);
	});

	it("keeps the attempt count visible on a huge error", async () => {
		sessionErrorState.open = false;
		render(SessionErrorAlert);

		emit("auth:session-error", {
			message: "x".repeat(400),
			unauthorized: false,
			kind: "Api",
			attempts: 3,
			transient: true,
		});
		await settle();

		expect(
			screen.getByText(
				`${"x".repeat(200)}…<+200 chars> (after 3 attempts)`,
			),
		).toBeTruthy();
	});

	it("summarizes a web page the refresh got instead of data", () => {
		sessionErrorState.message =
			"<!DOCTYPE html><html><head><title>Attention Required! | Cloudflare</title></head><body>Ray ID</body></html>";
		render(SessionErrorAlert);

		expect(
			screen.getByText(
				"The server returned a web page: “Attention Required! | Cloudflare”",
			),
		).toBeTruthy();
		expect(screen.queryByText(/Ray ID/)).toBeNull();
	});

	it("leaves a blocked retry to the request-blocked dialog", async () => {
		callMethodMock.mockRejectedValue({ kind: "RequestBlocked" });
		render(SessionErrorAlert);

		await fireEvent.click(button("Try again"));

		expect(requestBlockedAlertState.open).toBe(true);
		expect(toastErrorMock).not.toHaveBeenCalled();
		expect(sessionErrorState.open).toBe(true);
	});

	it("toasts a blocked retry once the dialog is muted for the session", async () => {
		requestBlockedAlertState.disable = true;
		callMethodMock.mockRejectedValue({ kind: "RequestBlocked" });
		render(SessionErrorAlert);

		await fireEvent.click(button("Try again"));

		expect(requestBlockedAlertState.open).toBe(false);
		expect(toastErrorMock).toHaveBeenCalledExactlyOnceWith(
			"Grindr is blocking your requests",
		);
	});

	it("stays open when the refresh fails for another reason", async () => {
		callMethodMock.mockRejectedValue({
			kind: "Http",
			message: "timed out",
		});
		render(SessionErrorAlert);

		await fireEvent.click(button("Try again"));

		expect(signOutMock).not.toHaveBeenCalled();
		expect(sessionErrorState.open).toBe(true);
		expect(toastErrorMock).toHaveBeenCalled();
	});

	it("speaks the active locale but copies the error in English", async () => {
		sessionErrorState.kind = "Api";
		sessionErrorState.attempts = 3;
		render(SessionErrorAlert);
		const copyButton = screen.getByRole("button", {
			name: "Copy error details",
		});
		await setLocale({ locale: "en-XA" });

		const dialog = screen.getByRole("alertdialog");
		const lines = [
			dialog.querySelector('[data-slot="alert-dialog-title"]'),
			dialog.querySelector('[data-slot="alert-dialog-description"]'),
			screen.getByText(/connection reset/),
			...within(dialog).getAllByRole("button"),
		].map((line) => line?.textContent.trim());
		expect(lines).toHaveLength(7);
		for (const line of lines) expect(line).toMatch(PSEUDO_MESSAGE);

		await fireEvent.click(copyButton);

		await vi.waitFor(() => {
			expect(writeTextMock).toHaveBeenCalledExactlyOnceWith(
				"connection reset (after 3 attempts)",
			);
		});
		expect(toastSuccessMock).toHaveBeenLastCalledWith(
			expect.stringMatching(PSEUDO_MESSAGE),
		);
	});

	it.each([
		{ outcome: "a session that is gone", error: { kind: "NotSignedIn" } },
		{ outcome: "a failure with no message", error: new Error("offline") },
	])(
		"words a retry that hits $outcome in the active locale",
		async ({ error }) => {
			callMethodMock.mockRejectedValue(error);
			render(SessionErrorAlert);
			const tryAgain = screen.getByRole("button", { name: "Try again" });
			await setLocale({ locale: "en-XA" });

			await fireEvent.click(tryAgain);

			expect(toastErrorMock).toHaveBeenCalledExactlyOnceWith(
				expect.stringMatching(PSEUDO_MESSAGE),
			);
		},
	);

	it("dismisses on Escape for as long as Dismiss would", async () => {
		const refused = {
			message: "Could not refresh the session",
			unauthorized: false,
			kind: "SessionStale",
			attempts: 3,
			transient: true,
		};
		sessionErrorState.open = false;
		render(SessionErrorAlert);
		emit("auth:session-error", refused);
		await settle();
		expect(sessionErrorState.open).toBe(true);

		await fireEvent.keyDown(document, { key: "Escape" });
		await vi.waitFor(() => expect(sessionErrorState.open).toBe(false));
		emit("auth:session-error", refused);
		await settle();

		expect(sessionErrorState.open).toBe(false);
	});

	it("marks Try again busy and locks every button while a retry is in flight", async () => {
		const finishRetry = hang(callMethodMock);
		render(SessionErrorAlert);
		await fireEvent.click(button("Try again"));

		expect(button("Try again").getAttribute("aria-busy")).toBe("true");
		for (const name of [
			"Copy error details",
			"Dismiss",
			"Sign out",
			"Try again",
		]) {
			expect(button(name).matches(":disabled")).toBe(true);
		}

		finishRetry();
		await vi.waitFor(() => expect(sessionErrorState.open).toBe(false));
	});

	it("keeps Escape and the back gesture from closing the dialog while a retry is in flight", async () => {
		const finishRetry = hang(callMethodMock);
		render(SessionErrorAlert);
		await fireEvent.click(button("Try again"));

		await fireEvent.keyDown(document, { key: "Escape" });
		expect(backGestureEventHandlers.size).toBe(1);
		for (const handler of backGestureEventHandlers.keys()) handler();

		expect(sessionErrorState.open).toBe(true);
		finishRetry();
		await vi.waitFor(() => expect(sessionErrorState.open).toBe(false));
	});

	it("moves the busy mark to Sign out once a retry finds the session gone", async () => {
		callMethodMock.mockRejectedValue({ kind: "NotSignedIn" });
		const finishSignOut = hang(signOutMock);
		render(SessionErrorAlert);

		await fireEvent.click(button("Try again"));

		await vi.waitFor(() => {
			expect(button("Sign out").getAttribute("aria-busy")).toBe("true");
		});
		expect(button("Try again").getAttribute("aria-busy")).toBe("false");
		expect(button("Try again").matches(":disabled")).toBe(true);
		finishSignOut();
		await vi.waitFor(() => expect(sessionErrorState.open).toBe(false));
	});
});

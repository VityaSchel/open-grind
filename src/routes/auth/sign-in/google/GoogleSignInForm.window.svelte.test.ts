// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import {
	afterEach,
	beforeAll,
	beforeEach,
	describe,
	expect,
	it,
	vi,
} from "vitest";

import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import {
	settled,
	toastsFake,
	updateApiFake,
} from "#lib/updates/updates-test-helpers.ts";

const fake = updateApiFake();
const toasts = toastsFake();
const { api } = fake;
const { callMethodMock, pageMock, toastMock } = vi.hoisted(() => ({
	callMethodMock: vi.fn(),
	pageMock: { url: new URL("http://localhost/auth/sign-in/google") },
	toastMock: { success: vi.fn(), error: vi.fn(), dismiss: vi.fn() },
}));

vi.mock("$app/navigation", () => ({ goto: vi.fn() }));
vi.mock("$app/state", () => ({ page: pageMock }));
vi.mock("#lib/api/methods.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/methods.ts")>()),
	callMethod: callMethodMock,
}));
vi.mock("svelte-sonner", () => ({ toast: toastMock }));
vi.mock("#lib/updates/index.ts", async () => ({
	...(await import("#lib/updates/types.ts")),
	...(await import("#lib/updates/components.ts")),
	...fake.api,
}));
vi.mock("#lib/updates/toasts.ts", () => toasts);

async function opened() {
	const { default: GoogleSignInForm } =
		await import("./GoogleSignInForm.svelte");
	render(GoogleSignInForm);
	await settled();
}

function button(name: string) {
	return screen.getByRole("button", { name });
}

function textOf(element: HTMLElement) {
	return element.textContent.replace(/\s+/g, " ").trim();
}

describe("GoogleSignInForm on desktop", () => {
	beforeAll(async () => {
		await import("./GoogleSignInForm.svelte");
	}, 30_000);

	beforeEach(() => {
		vi.clearAllMocks();
		fake.reset();
		runningOn("windows");
		vi.spyOn(console, "error").mockImplementation(() => {});
	});

	afterEach(() => {
		cleanup();
		resetPlatform();
		vi.restoreAllMocks();
	});

	it.each(["linux", "macos", "windows"] as const)(
		"switches between the sign-in window and the pasted token on %s",
		async (platform) => {
			runningOn(platform);
			await opened();

			expect(
				screen.getByText(
					"Google’s sign-in page opens in a new window.",
				),
			).toBeTruthy();
			expect(screen.queryByLabelText("Token")).toBeNull();
			expect(api.getInstalledVersion).not.toHaveBeenCalled();

			await fireEvent.click(button("paste the OAuth token manually"));

			expect(screen.getByLabelText("Token")).toBeTruthy();
			expect(screen.getAllByRole("listitem").map(textOf)).toEqual([
				"Install the Grindr Google OAuth extension in your browser.",
				"Click the extension’s icon, sign in with Google, and copy the token.",
				"Return to this screen, paste the token, and click “Sign in”.",
			]);
			expect(
				screen
					.getByRole("link", {
						name: "Grindr Google OAuth extension",
					})
					.getAttribute("href"),
			).toBe(
				"https://git.opengrind.org/open-grind/grindr-google-oauth-webextension#install",
			);

			await fireEvent.click(button("use the sign-in window"));

			expect(screen.queryByLabelText("Token")).toBeNull();
			expect(button("Continue")).toBeTruthy();
		},
	);

	it("opens the sign-in window from Continue", async () => {
		callMethodMock.mockReturnValue(new Promise(() => {}));
		await opened();

		await fireEvent.click(button("Continue"));
		await settled();

		expect(callMethodMock).toHaveBeenCalledExactlyOnceWith(
			"sign_in_with_google",
		);
		expect(button("Continue").getAttribute("aria-busy")).toBe("true");
	});

	it("signs in with the pasted token, trimmed", async () => {
		callMethodMock.mockReturnValue(new Promise(() => {}));
		await opened();
		await fireEvent.click(button("paste the OAuth token manually"));

		await fireEvent.input(screen.getByLabelText("Token"), {
			target: { value: "  pasted-token \n" },
		});
		await fireEvent.click(button("Sign in"));
		await settled();

		expect(callMethodMock).toHaveBeenCalledExactlyOnceWith(
			"sign_in_with_google_token",
			{ token: "pasted-token" },
		);
	});

	it.each([
		["sign-in-in-progress", "Google sign-in already in progress"],
		["sign-in-flow-ended", "Sign-in flow ended unexpectedly"],
		["sign-in-timed-out", "Sign-in timed out"],
	])(
		"explains a sign-in window that fails with %s",
		async (message, english) => {
			callMethodMock.mockRejectedValue({ kind: "Auth", message });
			await opened();

			await fireEvent.click(button("Continue"));
			await settled();

			expect(toastMock.error).toHaveBeenCalledExactlyOnceWith(english);
		},
	);
});

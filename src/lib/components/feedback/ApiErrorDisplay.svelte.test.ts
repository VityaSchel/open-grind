// @vitest-environment jsdom

import { cleanup, render, screen } from "@testing-library/svelte";
import { flushSync } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

import { ApiError } from "#lib/api/api-error.ts";
import { setLocale, SOURCE_LOCALE, t } from "#lib/i18n/index.ts";
import ApiErrorDisplay from "./ApiErrorDisplay.svelte";

const request = { method: "GET", path: "/v4/cascade", body: undefined };

const schemaMismatch = () =>
	new ApiError({
		message: "API response did not match cascadeV4Response",
		request,
		response: { status: 200, body: "{}" },
	});

function retryButton(): HTMLElement | undefined {
	return [...document.querySelectorAll("button")].find(
		(button) => button.textContent?.trim() === "Try again",
	);
}

afterEach(async () => {
	cleanup();
	await setLocale({ locale: SOURCE_LOCALE });
});

describe("ApiErrorDisplay", () => {
	it("offers a retry button for an error that cannot be classified as retryable", () => {
		const error = schemaMismatch();
		expect(error.retryable).toBe(false);

		render(ApiErrorDisplay, { props: { error, onRetry: vi.fn() } });

		expect(retryButton()).toBeDefined();
	});

	it("speaks the message as soon as it shows", () => {
		render(ApiErrorDisplay, {
			props: { error: schemaMismatch(), onRetry: vi.fn() },
		});

		expect(screen.getByRole("alert").textContent?.trim()).toBe(
			t("feedback.appError.unknown"),
		);
	});

	it("calls onRetry when it is pressed", () => {
		const onRetry = vi.fn();
		render(ApiErrorDisplay, {
			props: { error: schemaMismatch(), onRetry },
		});

		retryButton()?.click();

		expect(onRetry).toHaveBeenCalledOnce();
	});

	it("offers no retry button when the caller has no way to retry", () => {
		render(ApiErrorDisplay, { props: { error: schemaMismatch() } });

		expect(retryButton()).toBeUndefined();
	});

	it.each([
		["Connect", "Couldn’t connect to Grindr"],
		["Http", "Couldn’t get a response from Grindr"],
		["RequestBlocked", "Grindr is blocking your requests"],
		["NetworkBlocked", "Something is blocking your requests to Grindr"],
		["SessionStale", "Couldn’t refresh your session"],
	] as const)("blames %s for the failure it actually was", (kind, shown) => {
		render(ApiErrorDisplay, {
			props: {
				error: new ApiError({
					message: `${kind} failure`,
					request,
					kind,
				}),
			},
		});

		expect(screen.getByText(shown)).toBeTruthy();
	});

	it("keeps the server wording for a retryable kind it has no copy for", () => {
		const error = new ApiError({
			message: "Error 500: Internal Server Error",
			request,
			response: { status: 500, body: "{}" },
			kind: "Api",
		});
		expect(error.retryable).toBe(true);

		render(ApiErrorDisplay, { props: { error } });

		expect(screen.getByText("Grindr ran into a problem")).toBeTruthy();
	});

	it("stays vague when nothing classified the failure", () => {
		render(ApiErrorDisplay, { props: { error: schemaMismatch() } });

		expect(screen.getByText("Something went wrong")).toBeTruthy();
	});

	it("follows the interface language once rendered", async () => {
		const error = new ApiError({
			message: "Connect failure",
			request,
			kind: "Connect",
		});
		render(ApiErrorDisplay, { props: { error, onRetry: vi.fn() } });

		await setLocale({ locale: "en-XA" });
		flushSync();

		expect(screen.getByText(t("feedback.apiError.connect"))).toBeTruthy();
		expect(screen.queryByText("Couldn’t connect to Grindr")).toBeNull();
		expect(
			screen.getByRole("button", { name: t("common.actions.retry") }),
		).toBeTruthy();
		expect(
			screen.getByRole("button", { name: t("common.actions.copyError") }),
		).toBeTruthy();
	});
});

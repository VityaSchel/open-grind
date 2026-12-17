import { beforeEach, describe, expect, it, vi } from "vitest";

const { toastMock } = vi.hoisted(() => ({ toastMock: { error: vi.fn() } }));

vi.mock("svelte-sonner", () => ({ toast: toastMock }));
const { openExternalLinkMock } = vi.hoisted(() => ({
	openExternalLinkMock: vi.fn(),
}));

vi.mock("#lib/api/error-copy.ts", () => ({ promptCopyError: vi.fn() }));
vi.mock("#lib/platform/link-opener.ts", () => ({
	openExternalLink: openExternalLinkMock,
}));

import { ApiError, ProfileOutOfReachError } from "#lib/api/api-error.ts";
import { showErrorToast } from "./error-toast";

beforeEach(() => {
	vi.clearAllMocks();
});

describe("showErrorToast", () => {
	it("shows the toast under the caller's id so a repeat replaces it", () => {
		showErrorToast({ label: "Failed", error: new Error("x"), id: "same" });

		expect(toastMock.error).toHaveBeenCalledExactlyOnceWith(
			"Failed",
			expect.objectContaining({ id: "same" }),
		);
	});

	it("keeps the caller's id on a toast that offers a retry", () => {
		showErrorToast({
			label: "Failed",
			error: new Error("x"),
			onRetry: vi.fn(),
			id: "same",
		});

		expect(toastMock.error).toHaveBeenCalledExactlyOnceWith(
			"Failed",
			expect.objectContaining({ id: "same" }),
		);
	});

	it("links a profile out of reach to the guide on distant profiles", () => {
		const refusal = new ApiError({
			message: "websocket command chat.v1.message.send failed",
			request: { method: "WS", path: "chat.v1.message.send" },
			response: { status: 403, body: "" },
		});
		showErrorToast({ error: new ProfileOutOfReachError(refusal) });

		const [, options] = toastMock.error.mock.calls[0] as [
			string,
			{ action: { onClick: () => void } },
		];
		options.action.onClick();
		expect(openExternalLinkMock).toHaveBeenCalledExactlyOnceWith(
			"https://opengrind.org/guides/bypasses#distant-profiles",
		);
	});
});

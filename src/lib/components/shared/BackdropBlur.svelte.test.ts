// @vitest-environment jsdom

import { cleanup, render } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { SupportedPlatform } from "#lib/platform/os.ts";
import BackdropBlur from "./BackdropBlur.svelte";

const os = vi.hoisted(() => ({ platform: "macos" }));

vi.mock("@tauri-apps/plugin-os", () => ({ platform: () => os.platform }));

function renderBlur({
	platform,
	shape = "circle",
	light = false,
	src = "photo.jpg",
}: {
	platform: SupportedPlatform;
	shape?: "pill" | "circle";
	light?: boolean;
	src?: string | null;
}) {
	os.platform = platform;
	const { container } = render(BackdropBlur, { src, shape, light });
	return {
		blur: container.querySelector("span"),
		photo: container.querySelector("img"),
	};
}

afterEach(cleanup);

describe("BackdropBlur", () => {
	it.each([
		{ shape: "pill", light: false, token: "--bd-chip" },
		{ shape: "circle", light: false, token: "--bd-chip" },
		{ shape: "circle", light: true, token: "--bd-veil" },
	] as const)(
		"uses backdrop-filter on macOS, where WebKit repaints url() filters on the CPU: $shape, light $light",
		({ shape, light, token }) => {
			const { blur, photo } = renderBlur({
				platform: "macos",
				shape,
				light,
			});

			expect(blur?.classList).toContain(`backdrop-filter-(${token})`);
			expect(photo).toBeNull();
		},
	);

	it.each(["android", "ios", "linux", "windows"] as const)(
		"blurs a copy of the photo on %s",
		(platform) => {
			const { blur, photo } = renderBlur({ platform });

			expect(photo?.getAttribute("src")).toBe("photo.jpg");
			expect(photo?.parentElement?.classList).toContain(
				"filter-(--photo-blur-circle)",
			);
			expect(blur?.className).not.toContain("backdrop-filter");
		},
	);

	it.each(["macos", "android"] as const)(
		"draws nothing on %s until the photo has loaded",
		(platform) => {
			const { blur } = renderBlur({ platform, src: null });

			expect(blur).toBeNull();
		},
	);
});

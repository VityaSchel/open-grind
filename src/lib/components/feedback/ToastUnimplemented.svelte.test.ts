// @vitest-environment jsdom

import { cleanup, render } from "@testing-library/svelte";
import { afterEach, describe, expect, it } from "vitest";

import ToastUnimplemented from "./ToastUnimplemented.svelte";

afterEach(cleanup);

describe("ToastUnimplemented", () => {
	it("names the missing feature and links its issue", () => {
		const { container, getByRole } = render(ToastUnimplemented, {
			props: { message: "settings.app.pin.unimplemented", issue: 50 },
		});

		expect(container.textContent).toBe(
			" The PIN lock isn’t implemented yet. Follow the progress in #50.",
		);
		expect(getByRole("link", { name: "#50" }).getAttribute("href")).toBe(
			"https://git.opengrind.org/open-grind/open-grind/issues/50",
		);
	});
});

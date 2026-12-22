import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, describe, expect, it } from "vitest";

import OverlayProbe from "#lib/components/shared/fixtures/OverlayProbe.svelte";
import { runBackGestureHandlers } from "#lib/platform/back-gesture-event.svelte.ts";

const isShown = () =>
	screen.queryByRole("alertdialog")?.dataset.state === "open";

async function openAlert({ dismissible }: { dismissible?: boolean } = {}) {
	const { rerender } = render(OverlayProbe, {
		overlay: "alert dialog",
		open: true,
		dismissible,
	});
	await tick();
	expect(isShown()).toBe(true);
	return { rerender };
}

const pressEscape = () => fireEvent.keyDown(document, { key: "Escape" });

afterEach(cleanup);

describe("AlertDialog", () => {
	it("closes on Back and lets the next one through", async () => {
		await openAlert();

		expect(runBackGestureHandlers()).toBe(true);
		await tick();

		expect(isShown()).toBe(false);
		expect(runBackGestureHandlers()).toBe(false);
	});

	it("closes on Escape", async () => {
		await openAlert();

		await pressEscape();

		expect(isShown()).toBe(false);
	});

	it("swallows Back and Escape until it may be dismissed", async () => {
		const { rerender } = await openAlert({ dismissible: false });

		expect(runBackGestureHandlers()).toBe(true);
		await pressEscape();
		expect(isShown()).toBe(true);

		await rerender({ dismissible: true });
		await pressEscape();
		expect(isShown()).toBe(false);
	});
});

// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { installScreenReaderWatch } from "#lib/platform/screen-reader.svelte.ts";
import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import MediaSlotGrid from "./MediaSlotGrid.svelte";

const onReorder = vi.fn();

const photos = ["a", "b", "c"].map((key, index) => ({
	key,
	src: `https://example.invalid/${key}.jpg`,
	alt: `Photo in slot ${index + 1}`,
	deleteLabel: `Remove photo in slot ${index + 1}`,
	onDelete: () => {},
}));

function renderGrid({
	slots = photos,
	disabled = false,
}: { slots?: typeof photos; disabled?: boolean } = {}) {
	return render(MediaSlotGrid, { props: { slots, disabled, onReorder } });
}

const buttonNames = () =>
	screen
		.queryAllByRole("button")
		.map((button) => button.getAttribute("aria-label"));

const announced = () => screen.getByRole("status").textContent?.trim();

async function activate(name: string): Promise<void> {
	const button = screen.getByRole("button", { name });
	button.focus();
	await fireEvent.pointerDown(button, { pointerType: "mouse", button: 0 });
	await fireEvent.pointerUp(button, { pointerType: "mouse", button: 0 });
	await fireEvent.click(button, { detail: 1 });
	await tick();
}

function turnTalkBack(on: boolean): void {
	window.__AndroidTalkBack = { running: () => on };
	installScreenReaderWatch();
}

beforeEach(() => {
	runningOn("android");
	turnTalkBack(true);
});

afterEach(() => {
	cleanup();
	turnTalkBack(false);
	delete window.__AndroidTalkBack;
	delete window.__AndroidOnTalkBackChange;
	onReorder.mockReset();
	resetPlatform();
});

describe("moving a photo while TalkBack runs", () => {
	it("picks a photo up with one tap and places it with another", async () => {
		renderGrid();

		await activate("Move: Photo in slot 1");
		expect(announced()).toBe("Picked up at 1 of 3");
		expect(buttonNames()).toEqual([
			"Cancel move",
			"Place at 2 of 3",
			"Place at 3 of 3",
		]);

		await activate("Place at 3 of 3");
		expect(onReorder).toHaveBeenCalledExactlyOnceWith({ from: 0, to: 2 });
		expect(announced()).toBe("Dropped at 3 of 3");
		expect(buttonNames()).toContain("Move: Photo in slot 1");
	});

	it("puts the photo back on cancel", async () => {
		renderGrid();

		await activate("Move: Photo in slot 2");
		await activate("Cancel move");

		expect(onReorder).not.toHaveBeenCalled();
		expect(announced()).toBe("Move cancelled");
		expect(buttonNames()).toContain("Move: Photo in slot 2");
	});

	it("drops the keyboard hint, which a touch screen can't follow", () => {
		renderGrid();

		for (const cell of screen.getAllByRole("listitem"))
			expect(cell.hasAttribute("aria-describedby")).toBe(false);
	});

	it("offers no move while saving or for a lone photo", async () => {
		const { rerender } = renderGrid({ disabled: true });
		expect(buttonNames().join()).not.toContain("Move");

		await rerender({ disabled: false, slots: photos.slice(0, 1) });
		expect(buttonNames().join()).not.toContain("Move");
	});

	it("lets go when saving starts midway", async () => {
		const { rerender } = renderGrid();
		await activate("Move: Photo in slot 1");

		await rerender({ slots: photos, disabled: true, onReorder });
		await rerender({ slots: photos, disabled: false, onReorder });

		expect(buttonNames()).toContain("Move: Photo in slot 1");
		expect(onReorder).not.toHaveBeenCalled();
	});
});

describe("moving a photo by tapping, without a screen reader", () => {
	beforeEach(() => turnTalkBack(false));

	it("picks a photo up with one tap and places it with another", async () => {
		renderGrid();

		await activate("Move: Photo in slot 2");
		expect(announced()).toBe("Picked up at 2 of 3");
		await activate("Place at 1 of 3");

		expect(onReorder).toHaveBeenCalledExactlyOnceWith({ from: 1, to: 0 });
	});

	it("keeps the keyboard hint on each photo", () => {
		renderGrid();

		for (const cell of screen.getAllByRole("listitem"))
			expect(cell.hasAttribute("aria-describedby")).toBe(true);
	});

	it("keeps a tapped photo picked up while focus moves to the next photo", async () => {
		renderGrid();

		await activate("Move: Photo in slot 1");
		screen.getByRole("button", { name: "Place at 2 of 3" }).focus();

		expect(buttonNames()).toContain("Cancel move");
	});
});

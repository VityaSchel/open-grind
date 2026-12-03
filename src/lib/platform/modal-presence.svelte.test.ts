// @vitest-environment jsdom

import { cleanup, render } from "@testing-library/svelte";
import { flushSync } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

import OverlayProbe from "#lib/components/shared/fixtures/OverlayProbe.svelte";
import { modalShowing, registerModal } from "./modal-presence.svelte";

vi.stubGlobal(
	"DOMRect",
	class {
		x = 0;
		y = 0;
		width = 0;
		height = 0;
	},
);
Element.prototype.scrollIntoView = () => {};

afterEach(cleanup);

const probeShown = () =>
	document.querySelector('[data-slot="overlay-probe"]') !== null;

describe("a registered modal", () => {
	it("shows until the last one of several is gone", () => {
		expect(modalShowing()).toBe(false);

		const first = registerModal();
		const second = registerModal();
		first();
		first();
		expect(modalShowing()).toBe(true);

		second();
		expect(modalShowing()).toBe(false);
	});

	it("is noticed by an effect that asks for it", () => {
		const seen: boolean[] = [];
		const stop = $effect.root(() => {
			$effect(() => {
				seen.push(modalShowing());
			});
		});
		flushSync();

		const unregister = registerModal();
		flushSync();
		unregister();
		flushSync();
		stop();

		expect(seen).toEqual([false, true, false]);
	});

	it("does not make the effect that registers it run again", () => {
		let runs = 0;
		const stop = $effect.root(() => {
			$effect(() => {
				runs += 1;
				return registerModal();
			});
		});
		flushSync();
		registerModal()();
		flushSync();

		expect(runs).toBe(1);
		stop();
		expect(modalShowing()).toBe(false);
	});
});

describe("what counts as a modal", () => {
	it.each([
		"dialog",
		"alert dialog",
		"drawer",
		"sheet",
		"command palette",
		"message context menu",
	] as const)(
		"a %s counts from opening until it is gone",
		async (overlay) => {
			const { rerender, unmount } = render(OverlayProbe, {
				overlay,
				open: false,
			});
			expect(modalShowing()).toBe(false);

			await rerender({ open: true });
			await vi.waitFor(() => expect(probeShown()).toBe(true));
			expect(modalShowing()).toBe(true);

			await rerender({ open: false });
			await vi.waitFor(() => expect(modalShowing()).toBe(false));
			unmount();
		},
	);

	it.each(["dropdown menu", "inbox context menu"] as const)(
		"a %s does not count",
		async (overlay) => {
			const { rerender } = render(OverlayProbe, { overlay, open: false });

			await rerender({ open: true });
			await vi.waitFor(() => expect(probeShown()).toBe(true));

			expect(modalShowing()).toBe(false);
		},
	);

	it("a modal that is torn down while open stops counting", async () => {
		const { unmount } = render(OverlayProbe, {
			overlay: "dialog",
			open: true,
		});
		await vi.waitFor(() => expect(modalShowing()).toBe(true));

		unmount();

		expect(modalShowing()).toBe(false);
	});
});

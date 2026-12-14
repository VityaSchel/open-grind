// @vitest-environment jsdom

import { beforeEach, describe, expect, it, vi } from "vitest";

import { activatesWithoutPointer } from "./activate-without-pointer";

const activate = vi.fn();

function card(): { card: HTMLElement; inner: HTMLButtonElement } {
	const card = document.createElement("div");
	card.setAttribute("role", "button");
	const inner = document.createElement("button");
	card.append(inner);
	document.body.replaceChildren(card);
	const { onkeydown, onclick } = activatesWithoutPointer(activate);
	card.addEventListener("keydown", onkeydown);
	card.addEventListener("click", onclick);
	return { card, inner };
}

function keydown({ key, repeat = false }: { key: string; repeat?: boolean }) {
	return new KeyboardEvent("keydown", {
		key,
		repeat,
		bubbles: true,
		cancelable: true,
	});
}

beforeEach(() => activate.mockReset());

describe("activatesWithoutPointer", () => {
	it("takes Enter and Space and leaves other keys alone", () => {
		const { card: target } = card();

		expect(target.dispatchEvent(keydown({ key: "Enter" }))).toBe(false);
		expect(target.dispatchEvent(keydown({ key: " " }))).toBe(false);
		expect(target.dispatchEvent(keydown({ key: "Tab" }))).toBe(true);

		expect(activate).toHaveBeenCalledTimes(2);
	});

	it("activates once while a key is held", () => {
		const { card: target } = card();

		target.dispatchEvent(keydown({ key: "Enter" }));
		target.dispatchEvent(keydown({ key: "Enter", repeat: true }));

		expect(activate).toHaveBeenCalledOnce();
	});

	it("takes only clicks that no pointer made", () => {
		const { card: target } = card();

		target.dispatchEvent(new MouseEvent("click", { detail: 1 }));
		expect(activate).not.toHaveBeenCalled();

		target.dispatchEvent(new MouseEvent("click", { detail: 0 }));
		expect(activate).toHaveBeenCalledOnce();
	});

	it("leaves a control inside to its own action", () => {
		const { inner } = card();

		expect(inner.dispatchEvent(keydown({ key: "Enter" }))).toBe(true);
		inner.dispatchEvent(
			new MouseEvent("click", { detail: 0, bubbles: true }),
		);

		expect(activate).not.toHaveBeenCalled();
	});
});

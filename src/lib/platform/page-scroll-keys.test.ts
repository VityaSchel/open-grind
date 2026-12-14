// @vitest-environment jsdom

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { scrollPageFromKeys } from "./page-scroll-keys";

const SCROLLER_HEIGHT = 400;

let release: () => void;
let middle: Element | null;

beforeEach(() => {
	middle = null;
	vi.spyOn(document, "elementFromPoint").mockImplementation(() => middle);
	release = scrollPageFromKeys();
});

afterEach(() => {
	release();
	vi.restoreAllMocks();
	document.body.replaceChildren();
});

function screen() {
	document.body.innerHTML = `
		<main style="overflow-y: auto"><p>Words</p><button>Inside</button></main>
		<nav><a href="/" tabindex="0">Browse</a><button>Action</button></nav>
		<div role="menu"><button>Item</button></div>
		<textarea></textarea>
	`;
	const main = document.querySelector("main")!;
	Object.defineProperties(main, {
		scrollHeight: { value: 2000 },
		clientHeight: { value: SCROLLER_HEIGHT },
	});
	const scrollTo = vi.fn<(to: ScrollToOptions) => void>();
	main.scrollTo = scrollTo as unknown as typeof main.scrollTo;
	middle = document.querySelector("p");
	return { main, scrollTo };
}

function press({
	key,
	on = document.body,
	...init
}: KeyboardEventInit & { key: string; on?: Element }): boolean {
	return on.dispatchEvent(
		new KeyboardEvent("keydown", {
			key,
			bubbles: true,
			cancelable: true,
			...init,
		}),
	);
}

const focused = (selector: string) => {
	const element = document.querySelector<HTMLElement>(selector)!;
	element.focus();
	return element;
};

describe("scroll keys with nothing focused", () => {
	it.each([
		{ key: "ArrowDown", top: 40 },
		{ key: "PageDown", top: 350 },
		{ key: " ", top: 350 },
		{ key: "End", top: 1600 },
	])("$key scrolls the screen in front to $top", ({ key, top }) => {
		const { scrollTo } = screen();

		expect(press({ key })).toBe(false);

		expect(scrollTo).toHaveBeenCalledExactlyOnceWith(
			expect.objectContaining({ top }),
		);
	});

	it("leaves keys that would not move the screen", () => {
		const { scrollTo } = screen();

		expect(press({ key: "Home" })).toBe(true);
		expect(press({ key: "a" })).toBe(true);
		expect(press({ key: "ArrowDown", metaKey: true })).toBe(true);

		expect(scrollTo).not.toHaveBeenCalled();
	});

	it("does nothing where nothing in front scrolls", () => {
		const { scrollTo } = screen();
		middle = document.querySelector("nav");

		expect(press({ key: "PageDown" })).toBe(true);

		expect(scrollTo).not.toHaveBeenCalled();
	});
});

describe("scroll keys with something focused", () => {
	it("scroll the screen from a bar outside it", () => {
		const { scrollTo } = screen();

		expect(press({ key: "PageDown", on: focused("nav a") })).toBe(false);

		expect(scrollTo).toHaveBeenCalledOnce();
	});

	it.each([
		{ key: "PageDown", selector: "main button" },
		{ key: " ", selector: "nav button" },
		{ key: "PageDown", selector: "[role=menu] button" },
		{ key: "End", selector: "textarea" },
	])("leave $key on $selector to the browser", ({ key, selector }) => {
		const { scrollTo } = screen();

		expect(press({ key, on: focused(selector) })).toBe(true);

		expect(scrollTo).not.toHaveBeenCalled();
	});
});

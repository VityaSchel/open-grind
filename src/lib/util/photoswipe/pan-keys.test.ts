// @vitest-environment jsdom

import { describe, expect, it, vi } from "vitest";
import type PhotoSwipeLightbox from "photoswipe/lightbox";

import { applyPhotoSwipePanKeys } from "./pan-keys";

type KeydownListener = (event: {
	originalEvent: KeyboardEvent;
	preventDefault: () => void;
}) => void;

const MOST_LEFT = -100;

function zoomedLightbox({ pannable = true, x = 0 } = {}) {
	const pan = { x, y: 7 };
	const slide = {
		pan,
		isPannable: () => pannable,
		panTo: vi.fn((toX: number, toY: number) => {
			pan.x = Math.min(0, Math.max(MOST_LEFT, toX));
			pan.y = toY;
		}),
	};
	let listener: KeydownListener = () => {};
	applyPhotoSwipePanKeys({
		pswp: { currSlide: slide },
		on: (_name: string, added: KeydownListener) => (listener = added),
	} as unknown as PhotoSwipeLightbox);
	return {
		pan,
		press(key: string, init: KeyboardEventInit & { on?: Element } = {}) {
			const { on = document.body, ...modifiers } = init;
			const originalEvent = new KeyboardEvent("keydown", {
				key,
				bubbles: true,
				cancelable: true,
				...modifiers,
			});
			on.dispatchEvent(originalEvent);
			const keepsPhoto = vi.fn();
			listener({ originalEvent, preventDefault: keepsPhoto });
			return keepsPhoto.mock.calls.length > 0;
		},
	};
}

describe("Left and Right on a zoomed photo", () => {
	it("pan it and leave the photo alone until its edge shows", () => {
		const lightbox = zoomedLightbox();

		expect(lightbox.press("ArrowRight")).toBe(true);
		expect(lightbox.pan).toEqual({ x: -80, y: 7 });
		expect(lightbox.press("ArrowRight")).toBe(true);
		expect(lightbox.pan.x).toBe(MOST_LEFT);
		expect(lightbox.press("ArrowRight")).toBe(false);

		expect(lightbox.press("ArrowLeft")).toBe(true);
		expect(lightbox.pan.x).toBe(-20);
	});

	it("change the photo when it is not zoomed", () => {
		const lightbox = zoomedLightbox({ pannable: false });

		expect(lightbox.press("ArrowRight")).toBe(false);
	});

	it("leave other keys, modified arrows and the reply field alone", () => {
		const lightbox = zoomedLightbox();
		const reply = document.createElement("textarea");
		document.body.append(reply);

		expect(lightbox.press("ArrowDown")).toBe(false);
		expect(lightbox.press("ArrowRight", { metaKey: true })).toBe(false);
		expect(lightbox.press("ArrowRight", { on: reply })).toBe(false);
		expect(lightbox.pan.x).toBe(0);
	});
});

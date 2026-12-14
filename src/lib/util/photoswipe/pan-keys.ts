import type PhotoSwipeLightbox from "photoswipe/lightbox";

import { typesText } from "#lib/util/text-entry.ts";

const PAN_STEP_PX = 80;

const panDirections: Partial<Record<string, 1 | -1>> = {
	ArrowLeft: 1,
	ArrowRight: -1,
};

// PhotoSwipe pans a zoomed photo with Up and Down, but with several photos its
// Left and Right always change the photo, so the sides stay out of reach.
export function applyPhotoSwipePanKeys(lightbox: PhotoSwipeLightbox): void {
	lightbox.on("keydown", (event) => {
		const { originalEvent } = event;
		const { key, altKey, ctrlKey, metaKey, shiftKey } = originalEvent;
		const direction = panDirections[key];
		const slide = lightbox.pswp?.currSlide;
		if (direction === undefined || !slide?.isPannable()) return;
		if (altKey || ctrlKey || metaKey || shiftKey) return;
		if (originalEvent.defaultPrevented || typesText(originalEvent.target))
			return;
		const before = slide.pan.x;
		slide.panTo(before + direction * PAN_STEP_PX, slide.pan.y);
		if (Math.abs(slide.pan.x - before) < 1) return;
		event.preventDefault();
		originalEvent.preventDefault();
	});
}

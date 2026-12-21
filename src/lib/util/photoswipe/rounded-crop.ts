import type PhotoSwipe from "photoswipe";
import type PhotoSwipeLightbox from "photoswipe/lightbox";

import { endAnimation } from "#lib/util/end-animation.ts";

const UNCROPPED = "inset(0% 0% 0% 0% round 0% / 0%)";

function percent(fraction: number): string {
	return `${(fraction * 100).toFixed(4)}%`;
}

function cornerRadius(element: HTMLElement | undefined): number {
	if (element === undefined) return 0;
	return parseFloat(getComputedStyle(element).borderTopLeftRadius) || 0;
}

function animateCrop(
	pswp: PhotoSwipe,
	{ from, to }: { from: string; to: string },
): Animation[] {
	const duration = parseFloat(
		pswp.element?.style.getPropertyValue("--pswp-transition-duration") ??
			"",
	);
	if (!(duration > 0)) return [];
	const slide = pswp.currSlide;
	const targets = [slide?.getPlaceholderElement(), slide?.content.element];
	return targets
		.filter((target) => target instanceof HTMLElement)
		.map((target) =>
			target.animate(
				[
					{ clipPath: from, easing: pswp.options.easing },
					{ clipPath: to },
				],
				{ duration, fill: "both" },
			),
		);
}

export function applyPhotoSwipeRoundedCrops(
	lightbox: PhotoSwipeLightbox,
): void {
	let crop: string | null = null;
	let closing: Animation[] = [];
	lightbox.addFilter("thumbBounds", (bounds, itemData) => {
		crop = null;
		const width = itemData.width ?? 0;
		const height = itemData.height ?? 0;
		if (bounds?.innerRect === undefined || width === 0 || height === 0)
			return bounds!;
		const { x, y, w, innerRect } = bounds;
		const h = (w * height) / width;
		const left = -innerRect.x;
		const top = -innerRect.y;
		const right = w - left - innerRect.w;
		const bottom = h - top - innerRect.h;
		const radius = cornerRadius(itemData.element);
		crop = `inset(${percent(top / h)} ${percent(right / w)} ${percent(bottom / h)} ${percent(left / w)} round ${percent(radius / w)} / ${percent(radius / h)})`;
		return { x, y, w };
	});
	lightbox.on("openingAnimationStart", () => {
		if (crop === null || !lightbox.pswp) return;
		const opening = animateCrop(lightbox.pswp, {
			from: crop,
			to: UNCROPPED,
		});
		for (const animation of opening)
			void animation.finished.then(
				() => endAnimation(animation),
				() => {},
			);
	});
	lightbox.on("closingAnimationStart", () => {
		if (crop !== null && lightbox.pswp)
			closing = animateCrop(lightbox.pswp, { from: UNCROPPED, to: crop });
	});
	lightbox.on("destroy", () => {
		closing.forEach(endAnimation);
		closing = [];
	});
}

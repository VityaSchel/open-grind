// @vitest-environment jsdom

import {
	cleanup,
	fireEvent,
	render,
	screen,
	within,
} from "@testing-library/svelte";
import PhotoSwipeLightbox from "photoswipe/lightbox";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const matureContent = vi.hoisted(() => ({ covered: false }));

vi.mock(
	"#lib/components/mature-content/mature-content.ts",
	async (importOriginal) => ({
		...(await importOriginal<
			typeof import("#lib/components/mature-content/mature-content.ts")
		>()),
		matureContentCovered: () => matureContent.covered,
	}),
);

import { DISTANT_PROFILES_GUIDE } from "#lib/grid/distant-profiles-guide.ts";
import { PSEUDO_MESSAGE } from "#lib/i18n/fixtures/pseudo-message.ts";
import { setLocale, SOURCE_LOCALE } from "#lib/i18n/index.ts";
import { runningOn } from "#lib/test/platform.ts";
import { isPhotoSwipeBusy } from "#lib/util/photoswipe/index.ts";
import * as safeArea from "#lib/util/safe-area.ts";
import ImageCarousel from "./ImageCarousel.svelte";

const PHOTO_HEIGHT = 540;
const FRACTIONAL_PHOTO_HEIGHT = 1648 / 3;
const SEVEN_PHOTOS = mediasOf(["a", "b", "c", "d", "e", "f", "g"]);

function mediasOf(hashes: string[]) {
	return hashes.map((mediaHash) => ({
		mediaHash,
		takenOnGrindr: null,
		createdAt: null,
	}));
}

const MEDIAS = mediasOf(["first", "second"]);

const photoLabels = (container: HTMLElement) =>
	[...container.querySelectorAll(".item")].map((item) =>
		item.getAttribute("aria-label"),
	);

function galleryOf({
	container,
	photoHeight,
}: {
	container: HTMLElement;
	photoHeight: number;
}) {
	const gallery = container.querySelector<HTMLElement>(".carousel")!;
	gallery.getBoundingClientRect = () => new DOMRect(0, 0, 0, photoHeight);
	Object.defineProperty(gallery, "clientHeight", {
		get: () => Math.floor(photoHeight),
	});
	return (scrollTop: number) => {
		gallery.scrollTop = scrollTop;
		return fireEvent.scroll(gallery);
	};
}

beforeEach(() => {
	runningOn("windows");
});

describe("ImageCarousel", () => {
	afterEach(async () => {
		cleanup();
		await setLocale({ locale: SOURCE_LOCALE });
	});
	afterEach(() => vi.restoreAllMocks());

	it("labels each photo with its position among the photos", () => {
		const { container } = render(ImageCarousel, {
			props: { medias: MEDIAS },
		});

		expect(photoLabels(container)).toEqual([
			"Profile photo 1 of 2",
			"Profile photo 2 of 2",
		]);
	});

	it("words the photo labels in the active locale", async () => {
		const { container } = render(ImageCarousel, {
			props: { medias: MEDIAS },
		});

		await setLocale({ locale: "en-XA" });

		const labels = photoLabels(container);
		for (const label of labels) expect(label).toMatch(PSEUDO_MESSAGE);
		expect(labels.map((label) => label?.match(/\d+/g))).toEqual([
			["1", "2"],
			["2", "2"],
		]);
	});

	it("explains a locked profile's missing photos with a link to the guide", () => {
		render(ImageCarousel, { props: { medias: [], locked: true } });

		expect(
			screen.getByText(
				"This profile is too far away for a free Grindr account",
			),
		).toBeTruthy();
		expect(
			screen
				.getByRole("link", { name: "Learn more" })
				.getAttribute("href"),
		).toBe(DISTANT_PROFILES_GUIDE);
	});

	it("shows the photos a locked profile still has", () => {
		const { container } = render(ImageCarousel, {
			props: { medias: MEDIAS, locked: true },
		});

		expect(photoLabels(container)).toEqual([
			"Profile photo 1 of 2",
			"Profile photo 2 of 2",
		]);
		expect(screen.queryByRole("link", { name: "Learn more" })).toBeNull();
	});

	it("waits for the viewer to open before sending a normalized reply", async () => {
		const onreply = vi.fn();
		const opened = vi.spyOn(PhotoSwipeLightbox.prototype, "loadAndOpen");
		const { getByRole } = render(ImageCarousel, {
			props: { medias: MEDIAS, onreply },
		});
		await import("photoswipe/lightbox");
		await new Promise((resolve) => setTimeout(resolve));
		await fireEvent.click(
			getByRole("link", { name: "Profile photo 1 of 2" }),
		);
		const textbox = await screen.findByRole("textbox", {
			name: "Reply to profile photo",
		});
		await fireEvent.input(textbox, {
			target: { value: "  Nice photo!  " },
		});
		const button = screen.getByRole<HTMLButtonElement>("button", {
			name: "Send reply",
		});
		const lightbox = opened.mock.contexts.at(-1) as PhotoSwipeLightbox;
		expect(lightbox.pswp?.opener.isOpening).toBe(true);
		expect(button.disabled).toBe(true);
		await vi.waitFor(() => expect(button.disabled).toBe(false));
		await fireEvent.click(button);
		await vi.waitFor(
			() =>
				expect(onreply).toHaveBeenCalledExactlyOnceWith({
					imageHash: "first",
					text: "Nice photo!",
				}),
			{ timeout: 3000 },
		);
		expect(screen.queryByRole("dialog")).toBeNull();
	});

	it("reserves the composer before calculating the opening animation", async () => {
		vi.spyOn(safeArea, "safeAreaInsets").mockReturnValue({
			top: 0,
			right: 0,
			bottom: 20,
			left: 0,
		});
		vi.spyOn(
			HTMLElement.prototype,
			"getBoundingClientRect",
		).mockImplementation(function (this: HTMLElement) {
			return this.classList.contains("pswp__reply-composer")
				? new DOMRect(0, 728, 400, 52)
				: new DOMRect();
		});
		const initialized = vi.spyOn(PhotoSwipeLightbox.prototype, "init");
		const { getByRole } = render(ImageCarousel, {
			props: { medias: MEDIAS, onreply: vi.fn() },
		});
		await vi.waitFor(() => expect(initialized).toHaveBeenCalledOnce());
		const lightbox = initialized.mock.contexts[0] as PhotoSwipeLightbox;
		let initialBottom: number | undefined;
		lightbox.on("initialLayout", () => {
			initialBottom = lightbox.options.paddingFn!(
				{ x: 400, y: 800 },
				{},
				0,
			).bottom;
		});
		await fireEvent.click(
			getByRole("link", { name: "Profile photo 1 of 2" }),
		);
		await vi.waitFor(() => expect(initialBottom).toBe(72));
		await vi.waitFor(() => expect(lightbox.pswp?.opener.isOpen).toBe(true));
	});

	it("updates the reply layout when the profile loads before opening", async () => {
		const initialized = vi.spyOn(PhotoSwipeLightbox.prototype, "init");
		const { getByRole, rerender } = render(ImageCarousel, {
			props: { medias: MEDIAS },
		});
		await vi.waitFor(() => expect(initialized).toHaveBeenCalledOnce());
		await rerender({ medias: MEDIAS, onreply: vi.fn() });
		await fireEvent.click(
			getByRole("link", { name: "Profile photo 1 of 2" }),
		);
		const dialog = await screen.findByRole("dialog");
		expect(dialog.classList.contains("pswp--profile-reply")).toBe(true);
		expect(
			screen.getByRole("textbox", { name: "Reply to profile photo" }),
		).toBeTruthy();
		const lightbox = initialized.mock.contexts[0] as PhotoSwipeLightbox;
		await vi.waitFor(() => expect(lightbox.pswp?.opener.isOpen).toBe(true));
	});

	it("keeps an open viewer when the loaded profile enables replies", async () => {
		const insets = { top: 24, right: 14, bottom: 20, left: 12 };
		vi.spyOn(safeArea, "safeAreaInsets").mockReturnValue(insets);
		const onreply = vi.fn();
		const opened = vi.spyOn(PhotoSwipeLightbox.prototype, "loadAndOpen");
		const { getByRole, rerender } = render(ImageCarousel, {
			props: { medias: MEDIAS },
		});
		await import("photoswipe/lightbox");
		await new Promise((resolve) => setTimeout(resolve));
		await fireEvent.click(
			getByRole("link", { name: "Profile photo 1 of 2" }),
		);
		const lightbox = opened.mock.contexts.at(-1) as PhotoSwipeLightbox;
		await vi.waitFor(() => expect(lightbox.pswp?.opener.isOpen).toBe(true));
		const dialog = screen.getByRole("dialog");
		expect(
			screen.queryByRole("textbox", { name: "Reply to profile photo" }),
		).toBeNull();

		expect(lightbox.options.paddingFn!({ x: 400, y: 800 }, {}, 0)).toEqual({
			top: 0,
			right: 0,
			bottom: 0,
			left: 0,
		});
		const changed = vi.fn();
		lightbox.pswp!.on("change", changed);
		expect(lightbox.pswp!.options.imageClickAction).toBe("zoom-or-close");
		await rerender({ medias: MEDIAS, onreply });
		expect(lightbox.options.paddingFn!({ x: 400, y: 800 }, {}, 0)).toEqual({
			top: 0,
			right: 0,
			bottom: insets.bottom,
			left: 0,
		});
		expect(lightbox.pswp!.options.imageClickAction).toBe("zoom");
		expect(changed).not.toHaveBeenCalled();

		expect(screen.getByRole("dialog")).toBe(dialog);
		expect(lightbox.pswp?.opener.isOpen).toBe(true);
		await fireEvent.input(
			screen.getByRole("textbox", { name: "Reply to profile photo" }),
			{ target: { value: "Nice photo!" } },
		);
		const latestReply = vi.fn();
		await rerender({ medias: MEDIAS, onreply: undefined });
		expect(lightbox.pswp!.options.imageClickAction).toBe("zoom-or-close");
		await rerender({ medias: MEDIAS, onreply: latestReply });
		expect(changed).not.toHaveBeenCalled();
		await fireEvent.click(
			screen.getByRole("button", { name: "Send reply" }),
		);
		await vi.waitFor(() =>
			expect(latestReply).toHaveBeenCalledExactlyOnceWith({
				imageHash: "first",
				text: "Nice photo!",
			}),
		);
		expect(onreply).not.toHaveBeenCalled();
	});

	it("replies to the current photo after navigating in the viewer", async () => {
		const onreply = vi.fn();
		const opened = vi.spyOn(PhotoSwipeLightbox.prototype, "loadAndOpen");
		const { getByRole } = render(ImageCarousel, {
			props: { medias: MEDIAS, onreply },
		});
		await import("photoswipe/lightbox");
		await new Promise((resolve) => setTimeout(resolve));
		await fireEvent.click(
			getByRole("link", { name: "Profile photo 1 of 2" }),
		);
		const lightbox = opened.mock.contexts.at(-1) as PhotoSwipeLightbox;
		await vi.waitFor(() => expect(lightbox.pswp?.opener.isOpen).toBe(true));
		lightbox.pswp?.next();
		await fireEvent.input(
			screen.getByRole("textbox", { name: "Reply to profile photo" }),
			{ target: { value: "Nice photo!" } },
		);
		await fireEvent.click(
			screen.getByRole("button", { name: "Send reply" }),
		);
		await vi.waitFor(() =>
			expect(onreply).toHaveBeenCalledExactlyOnceWith({
				imageHash: "second",
				text: "Nice photo!",
			}),
		);
		expect(screen.queryByRole("dialog")).toBeNull();
	});

	it("pans a zoomed photo with the arrow keys before changing to the next one", async () => {
		const opened = vi.spyOn(PhotoSwipeLightbox.prototype, "loadAndOpen");
		const { getByRole } = render(ImageCarousel, {
			props: { medias: MEDIAS },
		});
		await import("photoswipe/lightbox");
		await new Promise((resolve) => setTimeout(resolve));
		await fireEvent.click(
			getByRole("link", { name: "Profile photo 1 of 2" }),
		);
		const lightbox = opened.mock.contexts.at(-1) as PhotoSwipeLightbox;
		await vi.waitFor(() => expect(lightbox.pswp?.opener.isOpen).toBe(true));
		const pswp = lightbox.pswp!;
		const slide = pswp.currSlide!;
		vi.spyOn(slide, "isPannable").mockReturnValue(true);
		vi.spyOn(slide, "panTo").mockImplementation((x) => {
			slide.pan.x = Math.max(-80, x);
		});

		await fireEvent.keyDown(document, { key: "ArrowRight" });
		expect(slide.pan.x).toBe(-80);
		expect(pswp.currIndex).toBe(0);

		await fireEvent.keyDown(document, { key: "ArrowRight" });
		expect(pswp.currIndex).toBe(1);
		pswp.close();
	});

	it("replies with the displayed hash after an earlier photo failed", async () => {
		const onreply = vi.fn();
		const opened = vi.spyOn(PhotoSwipeLightbox.prototype, "loadAndOpen");
		const { getByRole, unmount } = render(ImageCarousel, {
			props: { medias: MEDIAS, onreply },
		});
		await import("photoswipe/lightbox");
		await new Promise((resolve) => setTimeout(resolve));
		const first = getByRole("link", { name: "Profile photo 1 of 2" });
		await fireEvent.error(within(first).getByRole("presentation"));
		await vi.waitFor(() => expect(first.hasAttribute("href")).toBe(false));
		await fireEvent.click(
			getByRole("link", { name: "Profile photo 2 of 2" }),
		);
		const lightbox = opened.mock.contexts.at(-1) as PhotoSwipeLightbox;
		await vi.waitFor(() => expect(lightbox.pswp?.opener.isOpen).toBe(true));
		await fireEvent.input(
			screen.getByRole("textbox", { name: "Reply to profile photo" }),
			{ target: { value: "Nice photo!" } },
		);
		await fireEvent.click(
			screen.getByRole("button", { name: "Send reply" }),
		);
		await vi.waitFor(() =>
			expect(onreply).toHaveBeenCalledExactlyOnceWith({
				imageHash: "second",
				text: "Nice photo!",
			}),
		);
		expect(screen.queryByRole("dialog")).toBeNull();
		unmount();
	});

	it("keeps the first photo element when the one-photo list grows into the full list", async () => {
		const { container, rerender } = render(ImageCarousel, {
			props: { medias: MEDIAS.slice(0, 1) },
		});
		const first = container.querySelector("img");

		await rerender({ medias: MEDIAS });

		const images = container.querySelectorAll("img");
		expect(images).toHaveLength(2);
		expect(images.item(0)).toBe(first);
	});

	it("loads photos only two past the furthest one scrolled to, and never unloads them", async () => {
		const { container } = render(ImageCarousel, {
			props: { medias: SEVEN_PHOTOS },
		});
		const scrollTo = galleryOf({ container, photoHeight: PHOTO_HEIGHT });
		const scrollToPhoto = (position: number) =>
			scrollTo(position * PHOTO_HEIGHT);

		expect(container.querySelectorAll(".item img")).toHaveLength(3);
		expect(container.querySelectorAll(".item[href]")).toHaveLength(7);

		await scrollToPhoto(1);
		expect(container.querySelectorAll(".item img")).toHaveLength(4);

		await scrollToPhoto(2.25);
		expect(container.querySelectorAll(".item img")).toHaveLength(6);

		await scrollToPhoto(0);
		expect(container.querySelectorAll(".item img")).toHaveLength(6);
		expect(container.querySelectorAll(".item[href]")).toHaveLength(7);
	});

	it("counts a photo resting a sub-pixel past its fractional stop as the furthest one reached", async () => {
		const { container } = render(ImageCarousel, {
			props: { medias: SEVEN_PHOTOS },
		});
		const scrollTo = galleryOf({
			container,
			photoHeight: FRACTIONAL_PHOTO_HEIGHT,
		});

		await scrollTo(3 * FRACTIONAL_PHOTO_HEIGHT + 0.25);

		expect(container.querySelectorAll(".item img")).toHaveLength(6);
	});

	it("tracks a photo click as an opening lightbox until it unmounts", async () => {
		const { container, unmount } = render(ImageCarousel, {
			props: { medias: MEDIAS },
		});
		await import("photoswipe/lightbox");
		await new Promise((resolve) => setTimeout(resolve));

		container.querySelector("img")!.click();
		expect(isPhotoSwipeBusy()).toBe(true);

		unmount();
		expect(isPhotoSwipeBusy()).toBe(false);
	});

	it("releases the photo click when the gallery remounted before the lightbox loaded", async () => {
		const { container, rerender, unmount } = render(ImageCarousel, {
			props: { medias: MEDIAS },
		});
		await Promise.all([
			rerender({ medias: [] }),
			rerender({ medias: MEDIAS }),
		]);
		await import("photoswipe/lightbox");
		await new Promise((resolve) => setTimeout(resolve));

		container.querySelector("img")!.click();
		expect(isPhotoSwipeBusy()).toBe(true);

		unmount();
		expect(isPhotoSwipeBusy()).toBe(false);
	});
});

describe("ImageCarousel with mature content covered", () => {
	const THREE_PHOTOS = SEVEN_PHOTOS.slice(0, 3);
	const showLinks = () =>
		screen.getAllByRole("link", { name: "Show mature content" });

	beforeEach(() => {
		matureContent.covered = true;
	});

	afterEach(() => {
		cleanup();
		matureContent.covered = false;
	});

	it("is one Tab stop, resting on the first photo's Show link", async () => {
		const { container } = render(ImageCarousel, {
			props: { medias: THREE_PHOTOS },
		});
		await tick();

		const carousel = container.querySelector<HTMLElement>(".carousel")!;
		const tabStops = [
			...carousel.querySelectorAll<HTMLElement>("a[href], [tabindex]"),
		].filter((element) => element.tabIndex >= 0);
		expect(showLinks()).toHaveLength(THREE_PHOTOS.length);
		expect(tabStops).toEqual([showLinks()[0]]);
	});

	it("walks the Show links with the down arrow", async () => {
		render(ImageCarousel, { props: { medias: THREE_PHOTOS } });
		await tick();
		const [first, second] = showLinks();
		first!.focus();

		await fireEvent.keyDown(first!, { key: "ArrowDown" });

		await vi.waitFor(() => expect(document.activeElement).toBe(second));
	});
});

<script lang="ts">
	import LockIcon from "phosphor-svelte/lib/LockIcon";
	import { untrack } from "svelte";
	import z from "zod";
	import type PhotoSwipeLightbox from "photoswipe/lightbox";

	import { matureContentCovered } from "#lib/components/mature-content/mature-content.ts";
	import UserSilhouette from "#lib/components/profile/UserSilhouette.svelte";
	import PageIndicator from "#lib/components/shared/PageIndicator.svelte";
	import { buttonVariants } from "#lib/components/ui/button/index.ts";
	import Link from "#lib/components/ui/link/Link.svelte";
	import { DISTANT_PROFILES_GUIDE } from "#lib/grid/distant-profiles-guide.ts";
	import { formatDate, formatInteger } from "#lib/i18n/format.ts";
	import { followLocale, t } from "#lib/i18n/index.ts";
	import { profileMediaUrl } from "#lib/util/media.ts";
	import { applyThumbnailHandoff } from "#lib/util/photoswipe/gallery-lightbox.ts";
	import {
		applyPhotoSwipeBackGesture,
		applyPhotoSwipeErrorUi,
		applyPhotoSwipeLabels,
		applyPhotoSwipeOpenTracking,
		applyPhotoSwipeThumbDimensions,
		applyPhotoSwipeViewportSync,
		CLOSE_SVG,
		ZOOM_SVG,
	} from "#lib/util/photoswipe/index.ts";
	import { applyPhotoSwipePanKeys } from "#lib/util/photoswipe/pan-keys.ts";
	import { applyProfilePhotoReply } from "#lib/util/photoswipe/profile-photo-reply.ts";
	import { RovingFocusState } from "#lib/util/roving-focus-state.svelte.ts";
	import { devicePixelHeight } from "./device-pixel-height";
	import ImageCarouselItem from "./ImageCarouselItem.svelte";

	let {
		medias,
		own = false,
		locked = false,
		onreply,
	}: {
		medias: {
			mediaHash: string;
			takenOnGrindr: boolean | null;
			createdAt: number | null;
		}[];
		own?: boolean;
		locked?: boolean;
		onreply?: (reply: { imageHash: string; text: string }) => void;
	} = $props();

	const PHOTOS_LOADED_AHEAD = 2;
	const SUBPIXEL_SNAP_PX = 1;
	const COVER_SHOW_LINK = '[data-slot="mature-content-cover"] a[href]';

	const covered = $derived(!own && matureContentCovered());

	function coverShowLinks(item: HTMLElement) {
		return [...item.querySelectorAll<HTMLElement>(COVER_SHOW_LINK)];
	}

	const photos = new RovingFocusState({
		keys: () => [...medias.keys()],
		orientation: "vertical",
		followScroll: "first-visible",
		get cells() {
			return covered ? coverShowLinks : undefined;
		},
	});

	let gallery: HTMLDivElement | null = $state(null);
	let viewer = $state.raw<PhotoSwipeLightbox>();
	let reach = $state(PHOTOS_LOADED_AHEAD);
	let refreshReply = () => {};
	const replyEnabled = $derived(!!onreply);
	const mainClass = $derived(
		`pswp--buttons-visible pswp--profile-carousel${replyEnabled ? " pswp--profile-reply" : ""}`,
	);

	function raiseReach(index: number) {
		if (index > reach) reach = index;
	}

	$effect(() => {
		if (!gallery) return;
		let disposed = false;
		let lightbox: PhotoSwipeLightbox | undefined;
		let stopOpenTracking: (() => void) | undefined;
		import("photoswipe/lightbox")
			.then(({ default: PhotoSwipeLightbox }) => {
				if (disposed || !gallery) return;
				lightbox = new PhotoSwipeLightbox({
					gallery,
					children: ".item[href]",
					pswpModule: () => import("photoswipe"),
					mainClass,
					closeSVG: CLOSE_SVG,
					zoomSVG: ZOOM_SVG,
				});
				applyPhotoSwipeErrorUi(lightbox);
				applyPhotoSwipeLabels(lightbox);
				applyPhotoSwipePanKeys(lightbox);
				applyPhotoSwipeThumbDimensions(lightbox);
				applyPhotoSwipeViewportSync(lightbox);
				applyPhotoSwipeBackGesture(lightbox);
				refreshReply = applyProfilePhotoReply(lightbox, {
					imageHash: (pswp) =>
						onreply
							? (
									pswp.currSlide?.data ??
									pswp.getItemData(pswp.currIndex)
								).element?.dataset.mediaHash
							: undefined,
					onreply: (reply) => onreply?.(reply),
				});
				stopOpenTracking = applyPhotoSwipeOpenTracking(lightbox);
				lightbox.on("beforeOpen", () => {
					raiseReach(medias.length - 1);
				});
				applyThumbnailHandoff({ lightbox, gallery });
				lightbox.on("change", () => {
					gallery?.scrollTo({
						top:
							lightbox?.pswp?.currSlide?.data.element
								?.offsetTop ?? 0,
						behavior: "instant",
					});
				});
				lightbox.on("uiRegister", () => {
					lightbox?.pswp?.ui?.registerElement({
						name: "created-at-label",
						order: 9,
						appendTo: "root",
						onInit(element, pswp) {
							setTimeout(() => {
								const { data: createdAt } = z.coerce
									.number()
									.int()
									.safeParse(
										pswp.currSlide?.data.element?.dataset
											.createdAt,
									);
								if (
									createdAt === undefined ||
									pswp.isDestroying
								) {
									return;
								}
								pswp.on(
									"destroy",
									followLocale(() => {
										element.textContent = formatDate({
											date: createdAt,
											preset: "dayMonthYear",
										});
									}),
								);
							}, 0);
						},
					});
				});

				lightbox.init();
				viewer = lightbox;
			})
			.catch((error) => console.error(error));
		return () => {
			disposed = true;
			lightbox?.destroy();
			stopOpenTracking?.();
		};
	});

	$effect(() => {
		const enabled = replyEnabled;
		const lightbox = viewer;
		if (!lightbox) return;
		lightbox.options.mainClass = mainClass;
		const pswp = lightbox.pswp;
		if (!pswp) return;
		untrack(() => {
			pswp.element?.classList.toggle("pswp--profile-reply", enabled);
			refreshReply();
		});
	});

	let scrollPosition = $state(0);
</script>

<div
	class="relative aspect-3/4 h-auto max-h-photo w-full"
	{@attach devicePixelHeight}
>
	{#if medias.length}
		<div
			data-slot="image-carousel-scroller"
			class="carousel relative flex size-full max-h-(--device-pixel-height) snap-y snap-mandatory flex-col overflow-auto *:snap-center"
			bind:this={gallery}
			{@attach photos.container}
			onscroll={() => {
				if (!gallery) return;
				const photoHeight = gallery.getBoundingClientRect().height;
				scrollPosition = gallery.scrollTop / photoHeight;
				const lastVisible = Math.ceil(
					(gallery.scrollTop - SUBPIXEL_SNAP_PX) / photoHeight,
				);
				raiseReach(lastVisible + PHOTOS_LOADED_AHEAD);
			}}
		>
			{#each medias as { mediaHash, createdAt }, index (mediaHash + index)}
				{@const src = profileMediaUrl({ mediaHash, size: "full" })}
				<ImageCarouselItem
					{@attach photos.item(index)}
					{src}
					{mediaHash}
					eager={index <= reach}
					{createdAt}
					{covered}
					label={t("profile.imageCarousel.a11y.photo", {
						position: formatInteger(index + 1),
						total: formatInteger(medias.length),
					})}
				/>
			{/each}
		</div>
		<PageIndicator
			count={medias.length}
			position={scrollPosition}
			class="absolute top-1/2 right-2 -translate-y-1/2"
		/>
	{:else if locked}
		<div
			data-slot="image-carousel-locked"
			class="absolute flex size-full flex-col items-center justify-center gap-3 bg-neutral-700 p-8 text-center font-medium text-balance text-neutral-100"
		>
			<LockIcon
				weight="fill"
				class="aspect-square h-auto w-1/6"
				aria-hidden="true"
			/>
			<p>{t("profile.imageCarousel.locked")}</p>
			<Link
				href={DISTANT_PROFILES_GUIDE}
				class={buttonVariants({ variant: "secondary" })}
			>
				{t("common.actions.learnMore")}
			</Link>
		</div>
	{:else}
		<div class="absolute size-full bg-neutral-700">
			<UserSilhouette
				class="absolute top-1/2 left-1/2 size-3/4 -translate-1/2"
			/>
		</div>
	{/if}
</div>

<style lang="postcss">
	@reference "$layout";
	.carousel::-webkit-scrollbar {
		display: none;
	}
	:global {
		.pswp--profile-carousel .pswp__button:not(.pswp__button--close) {
			display: none;
		}
		.pswp--profile-reply .pswp__reply-composer {
			@apply bg-background/60;
		}
		.pswp--profile-carousel .pswp__created-at-label {
			text-shadow: 1px 1px 3px var(--pswp-icon-color-secondary);
			@apply absolute bottom-0 left-1/2 flex w-full -translate-x-1/2 items-center justify-center bg-linear-to-t from-background/60 pt-4 font-medium text-white/90;
			height: calc(4rem + var(--safe-area-bottom));
			padding-bottom: calc(0.5rem + var(--safe-area-bottom));
		}
		.pswp--profile-reply .pswp__created-at-label {
			bottom: calc(
				var(--pswp-reply-composer-height) + var(--safe-area-bottom)
			);
			height: 2.5rem;
			padding-bottom: 0.5rem;
		}
	}
</style>

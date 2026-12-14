<script lang="ts">
	import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";

	import {
		albumCoverContent,
		albumItemCountLabel,
		albumMediaCounts,
		readyAlbumMedia,
	} from "#lib/components/album/album.ts";
	import AlbumPreview from "#lib/components/album/AlbumPreview.svelte";
	import MediaImage from "#lib/components/shared/MediaImage.svelte";
	import { Badge } from "#lib/components/ui/badge/index.ts";
	import { Button } from "#lib/components/ui/button/index.ts";
	import { formatInteger } from "#lib/i18n/format.ts";
	import { t } from "#lib/i18n/index.ts";
	import type { AlbumContent } from "#lib/model/messaging/albums.ts";
	import type {
		PendingUpload,
		UploadLimits,
	} from "../album-uploads/album-uploads-state.svelte";
	import { albumUpdatedLabel } from "./album-updated-label";
	import AlbumHeaderLayout from "./AlbumHeaderLayout.svelte";
	import AlbumNameField from "./AlbumNameField.svelte";

	let {
		albumId,
		albumName = $bindable(),
		content,
		pending,
		limits,
		sharedCount,
		updatedAt,
		onOpenShares,
	}: {
		albumId: number;
		albumName: string;
		content: AlbumContent[];
		pending: PendingUpload[];
		limits: UploadLimits | null;
		sharedCount: number;
		updatedAt: string;
		onOpenShares: () => void;
	} = $props();

	const counts = $derived(albumMediaCounts({ content, pending }));
	const itemCountLabel = $derived(
		limits === null
			? albumItemCountLabel(counts.photos + counts.videos)
			: t("media.albums.editor.header.mediaUsage", {
					photos: formatInteger(counts.photos),
					maxPhotos: formatInteger(limits.maxContentItemsPerAlbum),
					videos: formatInteger(counts.videos),
					maxVideos: formatInteger(limits.maxVideosPerAlbum),
				}),
	);
	const updatedLabel = $derived(
		t("media.albums.editor.header.updated", {
			date: albumUpdatedLabel(updatedAt),
		}),
	);
	const cover = $derived(albumCoverContent(content));
	const readyMedia = $derived(readyAlbumMedia(content));
</script>

<AlbumHeaderLayout>
	{#snippet preview()}
		{#if cover === undefined}
			<MediaImage src={null} class="aspect-3/4 w-full rounded-xl" />
		{:else}
			<AlbumPreview
				{albumId}
				coverUrl={cover.thumbUrl}
				hasPhoto={readyMedia.hasPhoto}
				hasVideo={readyMedia.hasVideo}
				ourAlbum
				label={t("media.albums.editor.header.a11y.preview")}
				class="aspect-3/4 w-full"
				contentClass="rounded-xl"
			/>
		{/if}
	{/snippet}
	<AlbumNameField bind:value={albumName} />
	<Button
		variant="ghost"
		class="mt-1 h-[max(--spacing(11),1lh+--spacing(2))] w-full justify-between"
		onclick={onOpenShares}
	>
		<span class="truncate">
			{t("media.albums.editor.header.sharedWith")}
		</span>
		<span class="flex items-center gap-1.5">
			<Badge variant="secondary">{formatInteger(sharedCount)}</Badge>
			<CaretRightIcon class="size-4" />
		</span>
	</Button>
	<div
		class="flex items-baseline justify-between gap-2 px-1 text-xs text-muted-foreground"
	>
		<span class="truncate">{updatedLabel}</span>
		<span class="shrink-0">{itemCountLabel}</span>
	</div>
</AlbumHeaderLayout>

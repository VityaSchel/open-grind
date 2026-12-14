<script lang="ts">
	import { PUBLIC_ENABLE_BLUR_EFFECTS } from "$app/env/public";
	import ChatIcon from "phosphor-svelte/lib/ChatIcon";
	import StarIcon from "phosphor-svelte/lib/StarIcon";
	import type { Snippet } from "svelte";

	import { matureContentCovered } from "#lib/components/mature-content/mature-content.ts";
	import DisplayName from "#lib/components/profile/DisplayName.svelte";
	import DistanceFormatted from "#lib/components/profile/DistanceFormatted.svelte";
	import ProfileRightNowIndicator from "#lib/components/profile/ProfileRightNowIndicator.svelte";
	import ProfileStatusIndicator from "#lib/components/profile/ProfileStatusIndicator.svelte";
	import UserAvatar from "#lib/components/profile/UserAvatar.svelte";
	import BackdropBlur from "#lib/components/shared/BackdropBlur.svelte";
	import { Badge } from "#lib/components/ui/badge/index.ts";
	import { t } from "#lib/i18n/index.ts";
	import Rich from "#lib/i18n/Rich.svelte";
	import { profileMediaUrl } from "#lib/util/media.ts";
	import type { RightNowStatus } from "#lib/model/right-now/index.ts";

	const UNREAD_COUNT_CAP = 99;

	let {
		mediaHash = null,
		displayName = null,
		age = null,
		distance = null,
		unread = null,
		onlineUntil = null,
		isFavorite = false,
		isVisiting = false,
		hadRecentChat = false,
		rightNow = "NOT_ACTIVE",
		anonymous = false,
		href = null,
		onclick,
		class: className,
		overlay,
	}: {
		mediaHash?: string | null;
		displayName?: string | null;
		age?: number | null;
		distance?: number | null;
		unread?: number | null;
		onlineUntil?: number | null;
		isFavorite?: boolean;
		isVisiting?: boolean;
		hadRecentChat?: boolean;
		rightNow?: RightNowStatus;
		anonymous?: boolean;
		href?: string | null;
		onclick?: (event: MouseEvent) => void;
		class?: import("svelte/elements").ClassValue;
		overlay?: Snippet<[string | null]>;
	} = $props();

	let loadedMediaHash = $state<string | null>(null);
	const photo = $derived(
		!PUBLIC_ENABLE_BLUR_EFFECTS &&
			!matureContentCovered() &&
			mediaHash !== null &&
			loadedMediaHash === mediaHash
			? profileMediaUrl({ mediaHash, size: "thumb" })
			: null,
	);
</script>

{#snippet srOnly(text: string)}<span class="sr-only">{text}</span>{/snippet}
{#snippet cappedCount(text: string)}
	<span class="text-3xs">{text}</span>
{/snippet}

{#snippet content()}
	<div class="absolute size-full bg-stone-700">
		<UserAvatar
			{mediaHash}
			class="size-full"
			size="xl"
			onload={() => (loadedMediaHash = mediaHash)}
		/>
	</div>
	{#if distance !== null}
		<span class="profile-card-distance absolute top-1 right-1.5">
			<DistanceFormatted {distance} />
		</span>
	{/if}
	{#if isFavorite || hadRecentChat}
		<div
			class="absolute inset-s-2 top-2 z-1 flex w-1/6 flex-col items-center gap-1"
		>
			{#if isFavorite}
				<div
					class="relative flex aspect-square h-auto w-full media-chip"
				>
					<BackdropBlur
						src={photo}
						shape="circle"
						class="-inset-px"
						photoClass="-inset-s-2 -top-2"
					/>
					<StarIcon
						weight="fill"
						class="m-auto size-4/6 text-yellow-500"
					/>
					<span class="sr-only"
						>{t("profile.favoriteStar.a11y.label")}</span
					>
				</div>
			{/if}
			{#if hadRecentChat}
				<div
					class="relative flex aspect-square h-auto w-full media-chip"
				>
					<BackdropBlur
						src={photo}
						shape="circle"
						class="-inset-px"
						photoClass={[
							"-inset-s-2",
							isFavorite
								? "top-[calc(-0.75rem-100cqw/6)]"
								: "-top-2",
						]}
					/>
					<ChatIcon
						weight="fill"
						class="m-auto size-3/5 -translate-y-px text-sky-400"
					/>
					<span class="sr-only"
						>{t("profile.miniCard.a11y.chattedRecently")}</span
					>
				</div>
			{/if}
		</div>
	{/if}
	{#if !anonymous}
		<div class="z-1 flex w-full items-center gap-0.5 p-0.5">
			<Badge
				variant="outline"
				class="relative max-w-full min-w-0 shrink gap-0 overflow-visible media-pill"
			>
				<BackdropBlur
					src={photo}
					shape="pill"
					class="-inset-px"
					photoClass="-inset-s-0.5 -bottom-0.5"
				/>
				<ProfileStatusIndicator
					{onlineUntil}
					{isVisiting}
					class="me-1"
				/>
				<ProfileRightNowIndicator status={rightNow} class="me-1" />

				<span
					class={[
						"block shrink truncate font-semibold",
						{ "text-foreground/50": !displayName },
					]}
				>
					<DisplayName name={displayName} />
				</span>
				{#if age !== null}
					,&nbsp;<span
						class="line-clamp-1 block max-w-full shrink-0 truncate"
					>
						{age}
					</span>
				{/if}
			</Badge>
			{#if unread !== null && unread > 0}
				<span
					class="flex size-[calc(var(--icon-unit)*5)] shrink-0 items-center justify-center rounded-full border border-black/20 bg-primary text-2xs font-semibold text-primary-foreground"
				>
					{#if unread > UNREAD_COUNT_CAP}
						<Rich
							key="profile.miniCard.cappedUnreadCount"
							count={UNREAD_COUNT_CAP}
							{cappedCount}
							{srOnly}
						/>
					{:else}
						<Rich
							key="profile.miniCard.unreadCount"
							count={unread}
							{srOnly}
						/>
					{/if}
				</span>
			{/if}
		</div>
	{/if}
	{@render overlay?.(photo)}
{/snippet}

{#if href !== null}
	<a
		{href}
		{onclick}
		aria-label={anonymous
			? t("profile.miniCard.a11y.anonymous")
			: undefined}
		class={[
			"@container relative flex aspect-square items-end overflow-hidden",
			className,
		]}
	>
		{@render content()}
	</a>
{:else}
	<div
		class={[
			"@container relative flex aspect-square items-end overflow-hidden",
			className,
		]}
	>
		{@render content()}
	</div>
{/if}

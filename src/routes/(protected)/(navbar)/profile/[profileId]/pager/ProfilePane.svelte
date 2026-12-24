<script lang="ts">
	import ArrowClockwiseIcon from "phosphor-svelte/lib/ArrowClockwiseIcon";

	import {
		BlockedProfileError,
		HiddenProfileError,
		isUnviewableProfileError,
		ProfileUnavailableError,
	} from "#lib/api/users/profiles.ts";
	import ApiErrorDisplay from "#lib/components/feedback/ApiErrorDisplay.svelte";
	import DataRefreshControl from "#lib/components/feedback/DataRefreshControl.svelte";
	import NotFound from "#lib/components/feedback/NotFound.svelte";
	import PageTitle from "#lib/components/shared/PageTitle.svelte";
	import { Button } from "#lib/components/ui/button/index.ts";
	import { Skeleton } from "#lib/components/ui/skeleton/index.ts";
	import { t } from "#lib/i18n/index.ts";
	import { scrollsToTopOnStatusBarTap } from "#lib/platform/status-bar-tap.ts";
	import type { RenderedGridProfile } from "#lib/grid/grid.ts";
	import BlockedProfile from "../BlockedProfile.svelte";
	import ProfileBottomNavBar from "../bottom-nav/ProfileBottomNavBar.svelte";
	import FavoriteNoteButton from "../favorite-note/FavoriteNoteButton.svelte";
	import HiddenProfile from "../HiddenProfile.svelte";
	import { holdsStillHere, holdsStillOnPull } from "../hold-still-on-pull";
	import ImageCarousel from "../ImageCarousel.svelte";
	import type { ProfileState } from "../profile-state.svelte";
	import ProfileBody from "../ProfileBody.svelte";
	import ProfilePreview from "../ProfilePreview.svelte";
	import ProfileTopNavBar from "../top-nav/ProfileTopNavBar.svelte";

	let {
		profileState,
		position,
		active,
		leaving,
		row,
		heroHash,
	}: {
		profileState: ProfileState;
		position: number;
		active: boolean;
		leaving: boolean;
		row: RenderedGridProfile | null;
		heroHash: string | null;
	} = $props();

	const holdsStill = holdsStillHere();

	let scroller = $state<HTMLElement | null>(null);

	const profile = $derived(profileState.profile);
	const error = $derived(profileState.error);
	const ourProfile = $derived(profileState.isOurProfile);
	const scrollerHooks = $derived(
		active ? { "data-slot": "profile-scroller" } : { tabindex: -1 },
	);
	const showsBottomBar = $derived(profile !== null && !ourProfile);
	const showsErrorScreen = $derived(
		error !== null && (row === null || isUnviewableProfileError(error)),
	);
	const titleName = $derived.by(() => {
		if (showsErrorScreen) return null;
		return profile === null
			? (row?.displayName ?? null)
			: profile.displayName;
	});
	const medias = $derived(
		profile?.medias ??
			(heroHash === null
				? []
				: [
						{
							mediaHash: heroHash,
							takenOnGrindr: null,
							createdAt: null,
						},
					]),
	);
</script>

{#if active}
	<PageTitle page={titleName ?? t("profile.page.title")} />
{/if}
<section
	data-slot="profile-pane"
	aria-hidden={active ? undefined : "true"}
	inert={leaving}
	class="absolute inset-y-0 w-full bg-background contain-strict"
	style:left="{position * 100}%"
>
	{#if showsErrorScreen}
		<main
			inert={!active}
			tabindex="-1"
			class="flex size-full overflow-y-auto pb-(--nav-height) outline-none"
		>
			{#if error instanceof BlockedProfileError}
				<BlockedProfile
					profileId={profileState.profileId}
					blockedByUs={error.blockedByUs}
					markViewable={() => profileState.markViewable()}
				/>
			{:else if error instanceof HiddenProfileError}
				<HiddenProfile
					profileId={profileState.profileId}
					changingViewability={profileState.changingViewability}
					markViewable={() => profileState.markViewable()}
				/>
			{:else if error instanceof ProfileUnavailableError}
				<NotFound />
			{:else}
				<ApiErrorDisplay
					{error}
					onRetry={() => profileState.retry()}
					class="m-auto"
				/>
			{/if}
		</main>
	{:else}
		{#if active}
			<DataRefreshControl
				container={scroller}
				updating={profileState.refreshing}
				failed={profileState.refreshFailed}
				position="top"
				onrefresh={() => profileState.refresh()}
			/>
		{/if}
		<div
			bind:this={scroller}
			{...scrollerHooks}
			class={[
				"@container h-full overflow-x-hidden overflow-y-auto overscroll-contain overscroll-x-auto",
				{
					"[scrollbar-gutter:stable]": holdsStill,
					"scroll-pb-nav-clear-above-safe-area": !showsBottomBar,
					"scroll-pb-profile-bar-clear": showsBottomBar,
				},
			]}
			{@attach active && scrollsToTopOnStatusBarTap}
		>
			<main
				inert={!active}
				tabindex="-1"
				data-refresh-content
				class="relative mx-auto min-h-overscrollable w-full max-w-200 outline-none"
			>
				<div
					data-slot="profile-photo-row"
					class={[
						"relative",
						{
							"before:absolute before:inset-x-[calc(50%-50cqw)] before:inset-y-0":
								holdsStill,
						},
					]}
					{@attach holdsStillOnPull}
				>
					{#if profile || medias.length > 0}
						<ImageCarousel
							{medias}
							own={ourProfile}
							locked={profile?.profileType === "PARTIAL"}
							onreply={profile && !ourProfile && active
								? (reply) => {
										if (active && !leaving)
											void profileState.replyToPhoto(
												reply,
											);
									}
								: undefined}
						/>
					{:else}
						<Skeleton
							class="aspect-3/4 h-auto max-h-photo w-full rounded-none"
						/>
					{/if}
				</div>
				{#if profile?.isFavorite && profileState.note && !ourProfile}
					<FavoriteNoteButton
						profileId={profile.profileId}
						note={profileState.note}
						onSave={(note) => profileState.setNote(note)}
					/>
				{/if}
				<ProfileTopNavBar
					profileId={profileState.profileId}
					{ourProfile}
					{profile}
					changingViewability={profileState.changingViewability}
					markBlocked={() => profileState.markBlocked()}
					markHidden={() => profileState.markHidden()}
					onFavorite={(isFavorite) =>
						profileState.setFavorite(isFavorite)}
				/>
				{#if profile}
					<ProfileBody {profileState} />
				{:else if row}
					<ProfilePreview {row} {ourProfile} />
					{#if error}
						<div class="flex justify-center">
							<Button
								variant="secondary"
								size="icon-lg"
								aria-label={t("common.actions.retry")}
								onclick={() => profileState.retry()}
							>
								<ArrowClockwiseIcon weight="bold" />
							</Button>
						</div>
					{/if}
				{:else}
					<div
						class={[
							"flex max-w-full flex-col gap-3.5 p-4",
							{ "pb-24": ourProfile, "pb-40": !ourProfile },
						]}
					>
						<Skeleton class="h-6 w-40 max-w-full" />
						<Skeleton class="h-3 w-30 max-w-full" />
						<Skeleton class="mt-0.5 h-3 w-50 max-w-full" />
						<div class="mt-2 flex flex-wrap gap-1">
							{#each [10, 12, 18, 16, 15] as w, i (i)}
								<Skeleton
									class="h-4.5 w-(--w)"
									--w="calc(var(--spacing) * {w})"
								/>
							{/each}
						</div>
						<Skeleton class="mt-2.25 h-27 w-full rounded-4xl" />
					</div>
				{/if}
			</main>
		</div>
		{#if profile}
			<ProfileBottomNavBar
				ourProfileId={profileState.ourProfileId}
				profileId={profile.profileId}
				tapType={profile.tapType}
				{active}
				onTap={(tapType) => profileState.setTap(tapType)}
				onAlreadyTapped={() => profileState.refresh()}
			/>
		{/if}
	{/if}
</section>

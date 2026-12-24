<script lang="ts">
	import { t } from "#lib/i18n/index.ts";
	import { bottomChrome } from "#lib/util/screen-chrome.svelte.ts";
	import type { TapType } from "#lib/model/interest/taps.ts";
	import OpenConversationButton from "./OpenConversationButton.svelte";
	import TapProfileButton from "./TapProfileButton.svelte";

	let {
		ourProfileId,
		profileId,
		tapType,
		active,
		onTap,
		onAlreadyTapped,
	}: {
		ourProfileId: number;
		profileId: number;
		tapType: TapType | null;
		active: boolean;
		onTap: (tapType: TapType | null) => void;
		onAlreadyTapped: () => void;
	} = $props();

	const isOurProfile = $derived(profileId === ourProfileId);
</script>

{#if !isOurProfile}
	<div
		inert={!active}
		class="absolute bottom-[calc(0.5rem+var(--nav-height)+var(--bar-content-gap))] left-1/2 w-90.5 max-w-full -translate-x-1/2 px-2"
		{@attach active && bottomChrome}
	>
		<nav
			aria-label={t("profile.bottomNav.a11y.navigation")}
			class="flex flex-row items-center gap-2 rounded-full bg-muted p-2 shadow-xl"
		>
			<OpenConversationButton {profileId} {ourProfileId} />
			<TapProfileButton {profileId} {tapType} {onTap} {onAlreadyTapped} />
		</nav>
	</div>
{/if}

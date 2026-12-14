<script lang="ts" module>
	import type { PlainMessageKey } from "#lib/i18n/index.ts";

	export type SubpageRoute = {
		title: PlainMessageKey;
		back: string;
		wide?: boolean;
	};
</script>

<script lang="ts">
	import { afterNavigate, beforeNavigate } from "$app/navigation";
	import { page } from "$app/state";
	import ArrowLeftIcon from "phosphor-svelte/lib/ArrowLeftIcon";
	import type { Snippet } from "svelte";

	import BackLink from "#lib/components/navigation/BackLink.svelte";
	import PageTitle from "#lib/components/shared/PageTitle.svelte";
	import ProgressiveBlur from "#lib/components/shared/ProgressiveBlur.svelte";
	import { t } from "#lib/i18n/index.ts";
	import { scrollsToTopOnStatusBarTap } from "#lib/platform/status-bar-tap.ts";
	import { goBack } from "#lib/util/history.ts";
	import { topChrome } from "#lib/util/screen-chrome.svelte.ts";
	import DiscardChangesDialog from "./DiscardChangesDialog.svelte";
	import { provideSubpageActions } from "./subpage-actions-context.svelte";
	import { provideUnsavedChangesGuard } from "./unsaved-changes-guard.svelte";

	let {
		routes,
		parent,
		children,
	}: {
		routes: Readonly<Record<string, SubpageRoute>>;
		parent: string;
		children?: Snippet;
	} = $props();

	const actions = provideSubpageActions();

	const current: Partial<SubpageRoute> & { back: string } = $derived(
		(page.route.id && routes[page.route.id]) ?? { back: parent },
	);

	const title = $derived(current.title === undefined ? "" : t(current.title));

	const unsavedChanges = provideUnsavedChangesGuard({
		goBack: () => goBack({ fallback: current.back }),
	});

	let scroller: HTMLDivElement | null = $state(null);
	const offsets: Record<string, number> = {};

	beforeNavigate(({ from }) => {
		if (from && scroller) offsets[from.url.pathname] = scroller.scrollTop;
	});

	afterNavigate(({ from, to, type }) => {
		if (!scroller || !to || type === "enter") return;
		const saved = offsets[to.url.pathname];
		if (type === "popstate") {
			if (saved !== undefined) scroller.scrollTop = saved;
			return;
		}
		const up = from?.url.pathname.startsWith(`${to.url.pathname}/`);
		scroller.scrollTop = up ? (saved ?? 0) : 0;
	});
</script>

{#if current.title !== undefined}
	<PageTitle page={title} />
{/if}

<ProgressiveBlur
	direction="topToBottom"
	class="fixed top-0 left-0 z-20 h-[calc(4.75rem+var(--safe-area-top))] w-full shrink-0 px-safe"
	bgClass="bg-linear-to-b from-background to-transparent"
	contentClass="flex items-center h-full pe-5.5 pt-(--safe-area-top)"
	tag="nav"
	aria-label={t("shell.subpageScreen.a11y.navigation")}
	{@attach topChrome}
>
	<BackLink
		href={current.back}
		class="flex h-full w-19 shrink-0 items-center justify-center rounded-full -outline-offset-2"
	>
		<ArrowLeftIcon size={32} />
	</BackLink>
	<svelte:element
		this={title === "" ? "div" : "h1"}
		class="min-w-0 flex-1 truncate"
	>
		{title}
	</svelte:element>
	{@render actions.snippet?.()}
</ProgressiveBlur>
<main class="screen-nav-host">
	<div
		bind:this={scroller}
		class="h-full w-full scroll-pt-header-clear-19 scroll-pb-nav-clear overflow-y-auto overscroll-none has-data-[slot=save-changes-bar]:scroll-pb-save-bar-clear"
		data-slot="subpage-scroller"
		{@attach scrollsToTopOnStatusBarTap}
	>
		<div
			class="flex min-h-full w-full px-4 pt-header-clear-19 pb-nav-clear"
		>
			<div
				class={[
					"mx-auto flex w-full flex-col gap-3 pb-16",
					{
						"max-w-media-panel": current.wide,
						"max-w-120": !current.wide,
					},
				]}
			>
				{@render children?.()}
			</div>
		</div>
	</div>
</main>
<DiscardChangesDialog
	bind:open={unsavedChanges.confirming}
	ondiscard={() => unsavedChanges.discard()}
/>

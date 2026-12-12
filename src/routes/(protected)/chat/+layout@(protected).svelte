<script lang="ts">
	import { page } from "$app/state";
	import { onDestroy, untrack } from "svelte";
	import type { Attachment } from "svelte/attachments";

	import {
		getOrCreateConversationsState,
		setConversations,
	} from "#lib/chat/conversations-context.svelte.ts";
	import { screenRoot } from "#lib/components/navigation/stack/screen-root.ts";
	import NavBar from "#lib/components/shared/NavBar.svelte";
	import PageTitle from "#lib/components/shared/PageTitle.svelte";
	import * as Card from "#lib/components/ui/card/index.ts";
	import * as Resizable from "#lib/components/ui/resizable/index.ts";
	import { t } from "#lib/i18n/index.ts";
	import { defaultConversationFilters } from "#lib/model/messaging/conversation-filters.ts";
	import { keepOutOfSequentialFocus } from "#lib/platform/sequential-focus.ts";
	import { below } from "#lib/util/breakpoints.svelte.ts";
	import ConversationScreen from "./[conversationId]/ConversationScreen.svelte";
	import {
		ComposerSheetsState,
		setComposerSheets,
	} from "./[conversationId]/message-composer/composer-sheets-state.svelte";
	import ComposerSheets from "./[conversationId]/message-composer/ComposerSheets.svelte";
	import { provideSendMediaOffer } from "./[conversationId]/message-composer/send-media/send-media-offer.svelte";
	import SendMediaDialog from "./[conversationId]/message-composer/send-media/SendMediaDialog.svelte";
	import {
		setVoiceRecordingKeeper,
		VoiceRecordingKeeper,
	} from "./[conversationId]/message-composer/voice-message/voice-recording-keeper.svelte";
	import ConversationsList from "./ConversationsList.svelte";
	import LiveStack from "./live-stack/LiveStack.svelte";

	let { data }: import("./$types").LayoutProps = $props();

	const conversations = untrack(() =>
		getOrCreateConversationsState(data.ourProfileId),
	);
	setConversations(conversations);
	setComposerSheets(new ComposerSheetsState());
	const voiceRecordings = setVoiceRecordingKeeper(new VoiceRecordingKeeper());
	onDestroy(() => {
		conversations.setFilters(defaultConversationFilters);
		voiceRecordings.destroy();
	});

	const CONVERSATIONS_LIST_MIN_WIDTH_PX = 200;
	const PAGE_CONTENT_MIN_WIDTH_PX = 280;
	const DOUBLE_TAP_MS = 400;
	const SEPARATOR_KEY_ACTIONS: Record<
		string,
		(pane: Resizable.Pane) => void
	> = {
		Enter: (pane) => (pane.isCollapsed() ? pane.expand() : pane.collapse()),
		Home: (pane) => pane.collapse(),
		End: (pane) => pane.resize(100),
	};

	let paneGroup: HTMLElement | null = $state(null);
	let conversationsListPane: Resizable.Pane | undefined = $state();
	let conversationsListCollapsedSizePercentage = $state(0);
	let conversationsListMinWidthPercentage = $state(0);
	let pageContentMinWidthPercentage = $state(0);

	$effect(() => {
		if (!paneGroup) return;
		const listRailPx = parseFloat(
			getComputedStyle(paneGroup).getPropertyValue("--list-rail"),
		);
		const observer = new ResizeObserver(() => {
			if (!paneGroup) return;
			conversationsListCollapsedSizePercentage =
				listRailPx / paneGroup.offsetWidth;
			conversationsListMinWidthPercentage =
				CONVERSATIONS_LIST_MIN_WIDTH_PX / paneGroup.offsetWidth;
			pageContentMinWidthPercentage =
				PAGE_CONTENT_MIN_WIDTH_PX / paneGroup.offsetWidth;
		});
		observer.observe(paneGroup);
		return () => observer.disconnect();
	});

	const conversationId = $derived(page.params.conversationId ?? null);

	const sendMediaOffer = provideSendMediaOffer();
	$effect(() => sendMediaOffer.keepFor(conversationId));

	const mobile = below("split");

	const sizeListFromSeparator: Attachment<HTMLElement> = (group) => {
		const onKeydown = (event: KeyboardEvent) => {
			const action = SEPARATOR_KEY_ACTIONS[event.key];
			const unmodified = !(
				event.altKey ||
				event.ctrlKey ||
				event.metaKey ||
				event.shiftKey
			);
			const onSeparator =
				event.target instanceof Element &&
				event.target.matches("[data-pane-resizer]");
			if (
				action === undefined ||
				!unmodified ||
				!onSeparator ||
				event.defaultPrevented ||
				conversationsListPane === undefined
			)
				return;
			event.preventDefault();
			action(conversationsListPane);
		};
		let lastTapAt = Number.NEGATIVE_INFINITY;
		const onClick = (event: MouseEvent) => {
			const onSeparator =
				event.target instanceof Element &&
				event.target.closest("[data-pane-resizer]") !== null;
			if (!onSeparator || conversationsListPane === undefined) return;
			if (event.timeStamp - lastTapAt > DOUBLE_TAP_MS) {
				lastTapAt = event.timeStamp;
				return;
			}
			lastTapAt = Number.NEGATIVE_INFINITY;
			SEPARATOR_KEY_ACTIONS.Enter?.(conversationsListPane);
		};
		const releaseTabOrder = keepOutOfSequentialFocus(group);
		group.addEventListener("keydown", onKeydown, { capture: true });
		group.addEventListener("click", onClick);
		return () => {
			group.removeEventListener("keydown", onKeydown, { capture: true });
			group.removeEventListener("click", onClick);
			releaseTabOrder();
		};
	};
</script>

{#snippet conversationScreen(id: string, leaving = false)}
	<ConversationScreen
		conversationId={id}
		ourProfileId={data.ourProfileId}
		{leaving}
	/>
{/snippet}

{#if conversationId === null}
	<PageTitle page={t("shell.navBar.tabs.inbox")} />
{/if}
{#if mobile.current}
	<div
		class="contents data-raised:fixed data-raised:inset-0 data-raised:block data-raised:**:data-[slot=live-stack-base]:invisible"
		{@attach screenRoot}
	>
		<LiveStack
			basePath="/chat"
			keyOf={(target) => target.params?.conversationId ?? null}
		>
			{#snippet base({ covered, uncovering })}
				<main class="flex min-h-0 flex-1 flex-col">
					<h1 class="sr-only">{t("shell.navBar.tabs.inbox")}</h1>
					<ConversationsList {covered} filtersLocked={uncovering} />
				</main>
				<NavBar ourProfileId={data.ourProfileId} />
			{/snippet}
			{#snippet sheet(id, { leaving })}
				<main class="flex min-h-0 flex-1 flex-col">
					{@render conversationScreen(id, leaving)}
				</main>
			{/snippet}
		</LiveStack>
	</div>
{:else}
	<main class="flex h-dvh w-full flex-1 p-safe">
		{#if conversationId === null}
			<h1 class="sr-only">{t("shell.navBar.tabs.inbox")}</h1>
		{/if}
		<Resizable.PaneGroup
			direction="horizontal"
			class="mx-auto h-auto! max-h-full max-w-300"
			bind:ref={paneGroup}
			autoSaveId="/(protected)/chat/layout"
			keyboardResizeBy={5}
			{@attach sizeListFromSeparator}
		>
			<Resizable.Pane
				bind:this={conversationsListPane}
				defaultSize={43}
				minSize={conversationsListMinWidthPercentage * 100}
				collapsedSize={conversationsListCollapsedSizePercentage * 100}
				collapsible
				class="min-w-list-rail"
			>
				<ConversationsList class="pe-0.75" />
			</Resizable.Pane>
			<Resizable.Handle
				class="cursor-col-resize! rounded-full bg-transparent px-2 -outline-offset-2"
				aria-label={t("chat.layout.a11y.resizeList")}
				aria-orientation="vertical"
				withHandle
			/>
			<Resizable.Pane
				defaultSize={57}
				minSize={pageContentMinWidthPercentage * 100}
			>
				<div class="h-full flex-1 self-stretch p-4 ps-1 pb-nav-clear">
					<Card.Root
						class={[
							"relative h-full gap-0 rounded-chat-panel p-0 dark:ring-neutral-800",
							{ "bg-card/20 ring-0": conversationId === null },
						]}
					>
						{#if conversationId === null}
							<Card.Content class="m-auto flex p-6">
								<span
									class="text-center text-xl text-muted-foreground"
								>
									{t("chat.layout.selectConversation")}
								</span>
							</Card.Content>
						{:else}
							{@render conversationScreen(conversationId)}
						{/if}
					</Card.Root>
				</div>
			</Resizable.Pane>
		</Resizable.PaneGroup>
	</main>
	<NavBar ourProfileId={data.ourProfileId} />
{/if}

{#if conversationId !== null}
	{#key conversationId}
		<ComposerSheets {conversationId} />
	{/key}
{/if}

<SendMediaDialog offer={sendMediaOffer} />

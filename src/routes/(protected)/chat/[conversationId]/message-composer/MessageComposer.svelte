<script lang="ts">
	import { onNavigate } from "$app/navigation";
	import { onDestroy, tick, untrack } from "svelte";

	import { showErrorToast } from "#lib/api/error-toast.ts";
	import { getConversations } from "#lib/chat/conversations-context.svelte.ts";
	import MessageTextInput from "#lib/components/shared/MessageTextInput.svelte";
	import { t } from "#lib/i18n/index.ts";
	import { draftFromMessage } from "#lib/model/messaging/messages.ts";
	import { dismissOnBackGesture } from "#lib/platform/back-gesture-event.svelte.ts";
	import { below } from "#lib/util/breakpoints.svelte.ts";
	import { bottomChrome } from "#lib/util/screen-chrome.svelte.ts";
	import type {
		ApiResponseMessage,
		MessageDraft,
	} from "#lib/model/messaging/messages.ts";
	import { getConversationState } from "../conversation-state.svelte";
	import ComposerAttachmentsTrigger from "./attachments/ComposerAttachmentsTrigger.svelte";
	import {
		type ComposerSheet,
		getComposerSheets,
	} from "./composer-sheets-state.svelte";
	import ComposerReplyPreview from "./ComposerReplyPreview.svelte";
	import ComposerSubmitButton from "./ComposerSubmitButton.svelte";
	import { setMessageComposerContext } from "./message-composer-context.svelte";
	import ComposerSendMedia from "./send-media/ComposerSendMedia.svelte";
	import ComposerStickersTrigger from "./stickers/ComposerStickersTrigger.svelte";
	import ComposerVoiceMessage from "./voice-message/ComposerVoiceMessage.svelte";
	import {
		getVoiceRecordingKeeper,
		hasVoiceRecordingKeeper,
	} from "./voice-message/voice-recording-keeper.svelte";

	let {
		conversationId,
		onSend,
		disabled,
		replyTo,
		onCancelReply,
		leaving = false,
		height = $bindable(0),
	}: {
		conversationId: string;
		onSend: (drafts: MessageDraft[]) => void | Promise<void>;
		disabled: boolean;
		replyTo?: ApiResponseMessage | null;
		onCancelReply?: () => void;
		leaving?: boolean;
		height?: number;
	} = $props();

	const statusId = $props.id();
	const { drafts } = getConversations();
	const sheets = getComposerSheets();
	const mobile = below("split");

	let textContent = $state(untrack(() => drafts.get(conversationId)));
	let form: HTMLFormElement | null = $state(null);
	let textInput: HTMLTextAreaElement | null = $state(null);
	let stickersTrigger: HTMLElement | null = $state(null);
	let attachmentsTrigger: HTMLElement | null = $state(null);
	let voiceMessage: ReturnType<typeof ComposerVoiceMessage> | undefined =
		$state();
	const keptRecording = hasVoiceRecordingKeeper()
		? getVoiceRecordingKeeper().recording
		: null;
	const recording = $derived(
		voiceMessage?.showing() ?? keptRecording?.showing ?? false,
	);
	const recordingFull = $derived(
		voiceMessage?.full() ?? keptRecording?.full ?? false,
	);
	const voiceUnderway = $derived(
		voiceMessage?.underway() ??
			(keptRecording !== null && keptRecording.phase !== "idle"),
	);
	let hasRecorded = $state(false);

	export function lockHintShowing(): boolean {
		return voiceMessage?.lockHintShowing() ?? false;
	}

	async function onSubmit() {
		const text = textContent.trim();
		if (text === "") return;
		try {
			await onSend([draftFromMessage({ type: "Text", body: { text } })]);
			textContent = "";
			drafts.discard(conversationId);
		} catch (error) {
			console.error(error);
			showErrorToast({
				label: t("chat.composer.errors.sendFailed"),
				error,
			});
		}
	}

	function remeasureBeforeResizeObserverCatchesUp() {
		if (form) height = form.clientHeight;
	}

	$effect(() => {
		const openedConversationId = conversationId;
		untrack(() => {
			const stored = drafts.open(openedConversationId);
			if (textContent === stored) return;
			textContent = stored;
			void tick().then(remeasureBeforeResizeObserverCatchesUp);
		});
		return () =>
			drafts.save({
				conversationId: openedConversationId,
				text: textContent,
			});
	});

	$effect(() => {
		drafts.autosave({ conversationId, text: textContent });
	});

	onNavigate(({ to }) => {
		if (to?.params?.conversationId !== conversationId)
			drafts.save({ conversationId, text: textContent });
	});

	// Arming a reply should hand the user straight back to the composer, which
	// on touch is also what raises the keyboard.
	$effect(() => {
		if (!replyTo || !textInput) return;
		if (
			untrack(
				() => voiceUnderway || sheets.hasOpenSheet({ conversationId }),
			)
		)
			return;
		textInput.focus();
	});

	dismissOnBackGesture({
		active: () => !voiceUnderway && !!replyTo,
		dismiss: () => onCancelReply?.(),
		layer: "screen",
	});

	const fadedWhileRecording = $derived([
		"transition-opacity duration-150 ease-[cubic-bezier(0.16,1,0.3,1)]",
		{ "pointer-events-none opacity-0": recording },
	]);

	$effect.pre(() => {
		if (recording) hasRecorded = true;
	});

	function takeTypedText(text: string) {
		if (!recording) textContent = text;
	}

	function focusTrigger({ sheet }: { sheet: ComposerSheet }) {
		const trigger =
			sheet === "attachments" && attachmentsTrigger?.isConnected
				? attachmentsTrigger
				: stickersTrigger;
		trigger?.focus();
	}

	const composerContext = () => ({
		conversationId,
		disabled,
		recording,
		sendMessages: onSend,
	});
	setMessageComposerContext(composerContext);
	onDestroy(
		sheets.bind({
			conversationState: getConversationState(),
			context: composerContext,
			focusTrigger,
		}),
	);
</script>

<form
	bind:this={form}
	data-slot="message-composer"
	class="absolute bottom-0 z-20 flex min-h-11 w-full min-w-0 shrink-0 flex-col gap-1 px-2 pb-2"
	bind:clientHeight={height}
	{@attach mobile.current && bottomChrome}
	oninput={remeasureBeforeResizeObserverCatchesUp}
	onsubmit={(event) => {
		event.preventDefault();
		onSubmit().catch((error) => console.error(error));
	}}
>
	{#if replyTo}
		<ComposerReplyPreview message={replyTo} onCancel={onCancelReply} />
	{/if}
	<div
		id={statusId}
		role="status"
		data-slot="message-composer-status"
		class="sr-only"
	>
		{#if recording && !recordingFull}
			{t("chat.composer.voiceMessage.a11y.recording")}
		{:else if hasRecorded}
			{t("chat.composer.voiceMessage.a11y.stopped")}
		{/if}
	</div>
	<div
		data-slot="message-composer-field"
		class={[
			"relative h-full w-full rounded-composer bg-popover bg-linear-to-r",
			{
				"from-input/50 to-input/50": !disabled,
				"from-input/25 to-input/25": disabled,
			},
		]}
	>
		<div class={fadedWhileRecording} inert={recording}>
			<ComposerStickersTrigger
				bind:ref={stickersTrigger}
				onClick={() =>
					sheets.setOpen({
						conversationId,
						sheet: "stickers",
						open: true,
					})}
			/>
		</div>
		<div class={fadedWhileRecording}>
			<MessageTextInput
				placeholder={t("common.chat.writeMessage")}
				padding="pr-[calc(--spacing(5)+var(--icon-unit)*5)] pl-[calc(--spacing(4.5)+var(--icon-unit)*5.5)] placeholder-shown:pr-[calc(--spacing(7)+var(--icon-unit)*10.5)]"
				filled={false}
				tabindex={recording ? -1 : undefined}
				aria-disabled={recording ? true : undefined}
				aria-describedby={recording ? statusId : undefined}
				{disabled}
				bind:value={() => textContent, takeTypedText}
				bind:ref={textInput}
				onbeforeinput={(event: InputEvent) => {
					if (recording) event.preventDefault();
				}}
				onEscape={voiceUnderway
					? () => voiceMessage?.dismiss()
					: onCancelReply}
			/>
		</div>
		<div class={fadedWhileRecording} inert={recording}>
			{#if textContent === ""}
				<ComposerAttachmentsTrigger
					bind:ref={attachmentsTrigger}
					onClick={() =>
						sheets.setOpen({
							conversationId,
							sheet: "attachments",
							open: true,
						})}
				/>
			{/if}
		</div>
		<ComposerVoiceMessage
			bind:this={voiceMessage}
			offered={textContent === ""}
			{leaving}
		>
			{#snippet otherwise()}
				<ComposerSubmitButton />
			{/snippet}
		</ComposerVoiceMessage>
	</div>
	{#key conversationId}
		<ComposerSendMedia />
	{/key}
</form>

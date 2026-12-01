<script lang="ts">
	import { beforeNavigate } from "$app/navigation";
	import { flushSync, onDestroy, type Snippet, untrack } from "svelte";

	import { getTextDirection } from "#lib/i18n/locale-state.svelte.ts";
	import { dismissOnBackGesture } from "#lib/platform/back-gesture-event.svelte.ts";
	import { excludeFromSystemGestures } from "#lib/platform/gesture-exclusion.ts";
	import { holdTouch } from "#lib/platform/held-touch.ts";
	import { modalShowing } from "#lib/platform/modal-presence.svelte.ts";
	import { stackInMotion } from "#lib/platform/system-back-gesture.svelte.ts";
	import { getMessageComposerContext } from "../message-composer-context.svelte";
	import ComposerVoiceMessageTrigger from "./ComposerVoiceMessageTrigger.svelte";
	import { ignoreEarlierPress } from "./press";
	import { VoiceGesture } from "./voice-gesture.svelte";
	import {
		getVoiceRecordingKeeper,
		hasVoiceRecordingKeeper,
		VoiceRecordingKeeper,
	} from "./voice-recording-keeper.svelte";
	import VoiceLockHint from "./VoiceLockHint.svelte";
	import VoiceRecorderCircle from "./VoiceRecorderCircle.svelte";
	import VoiceRecordingBar from "./VoiceRecordingBar.svelte";

	let {
		offered,
		leaving,
		otherwise,
	}: { offered: boolean; leaving: boolean; otherwise: Snippet } = $props();

	const context = getMessageComposerContext();
	const { conversationId, disabled } = $derived(context());

	let microphone = $state<HTMLElement | null>(null);
	let recorder = $state<HTMLElement | null>(null);
	let bar = $state<HTMLElement | null>(null);
	let lockHint = $state<ReturnType<typeof VoiceLockHint>>();
	let circle = $state<ReturnType<typeof VoiceRecorderCircle>>();
	let dragPxAtEnd = $state(0);
	let clicked = false;
	let startedByClick = false;
	let tookFocus = false;

	const sharedKeeper = hasVoiceRecordingKeeper();
	const keeper = sharedKeeper
		? getVoiceRecordingKeeper()
		: new VoiceRecordingKeeper();
	const { recording } = keeper;
	const takesOver = recording.phase !== "idle" || recording.ending !== null;
	const stopIgnoringEarlierPress =
		takesOver && keeper.pressing ? ignoreEarlierPress() : () => {};
	let adopted = $state(recording.showing || recording.ending === "sent");
	let refocus = $state(takesOver ? focusedRecordingPart() : null);
	if (takesOver) recording.lock();
	const letGo = keeper.hold({
		conversationId: () => context().conversationId,
		pressing: () => gesture.pressing,
		sendMessages: (drafts) => context().sendMessages(drafts),
	});

	function focusedRecordingPart(): "recorder" | "bar" | null {
		const focused = document.activeElement;
		if (focused?.closest('[data-slot="voice-recorder"]')) return "recorder";
		if (focused?.closest('[data-slot="voice-recording-bar"]')) return "bar";
		return null;
	}
	const gesture = new VoiceGesture({
		onTap: () => {
			startedByClick = clicked;
			void recording.start({ mode: "locked" });
		},
		onHold: () => {
			startedByClick = false;
			void recording.start({ mode: "hold" });
		},
		onRelease: () => {
			dragPxAtEnd = gesture.dragPx;
			recording.release();
		},
		onLock: () => recording.lock(),
		onCancel: () => dismiss(),
		onInterrupted: () => interrupt(),
		enabled: () =>
			offered &&
			!disabled &&
			!leaving &&
			!modalShowing() &&
			!stackInMotion() &&
			recording.acceptsPress,
		direction: getTextDirection,
	});

	const engaged = $derived(
		recording.phase !== "idle" ||
			recording.ending !== null ||
			gesture.ignoredPointerId !== null,
	);
	const microphoneShown = $derived(offered || engaged);
	const recorderShown = $derived(
		recording.showing || recording.ending === "sent",
	);
	const icon = $derived(microphone?.querySelector("svg") ?? null);

	export function showing(): boolean {
		return recording.showing;
	}

	export function full(): boolean {
		return recording.full;
	}

	export function lockHintShowing(): boolean {
		return lockHint?.showing() ?? false;
	}

	export function underway(): boolean {
		return recording.phase !== "idle";
	}

	export function dismiss(): void {
		recording.dismiss();
	}

	function cancel() {
		recording.cancel();
	}

	function interrupt() {
		recording.interrupt();
	}

	const microphoneHandlers = {
		...gesture.handlers,
		onclick(event: MouseEvent) {
			clicked = true;
			gesture.handlers.onclick(event);
			clicked = false;
		},
	};

	$effect.pre(() => {
		if (recording.phase !== "idle") return;
		untrack(() => {
			if (gesture.dragPx > 0) dragPxAtEnd = gesture.dragPx;
			gesture.reset();
		});
	});

	$effect.pre(() => {
		if (recording.showing) untrack(() => (dragPxAtEnd = 0));
	});

	$effect.pre(() => {
		if (!recording.full) return;
		untrack(() => {
			circle?.glideHome();
			gesture.reset();
		});
	});

	$effect(() => {
		if (recording.ending === "discarded") recording.exitFinished();
	});

	$effect.pre(() => {
		if (recording.phase === "idle" && recording.ending === null)
			adopted = false;
	});

	$effect.pre(() => {
		const shown = conversationId;
		untrack(() => {
			if (recording.conversationId !== shown) cancel();
		});
	});

	$effect.pre(() => {
		if (leaving) untrack(cancel);
		else if (disabled || modalShowing()) untrack(interrupt);
	});

	$effect.pre(() => {
		if (!offered && recording.phase === "starting") untrack(cancel);
	});

	beforeNavigate(({ from, to, willUnload }) => {
		const staysHere =
			!willUnload &&
			from !== null &&
			from.url.pathname === to?.url.pathname;
		if (staysHere || !underway()) return;
		cancel();
		flushSync();
	});

	dismissOnBackGesture({ active: underway, dismiss, layer: "screen" });

	$effect(() => {
		if (recording.phase !== "idle") return holdTouch();
	});

	$effect(() => {
		const listening = new AbortController();
		for (const part of [recorder, bar])
			part?.addEventListener("focusin", () => (tookFocus = true), {
				signal: listening.signal,
			});
		return () => listening.abort();
	});

	$effect(() => {
		const part =
			refocus === "recorder" ? recorder : bar?.querySelector("button");
		if (refocus === null || !part) return;
		untrack(() => {
			refocus = null;
			part.focus({ preventScroll: true });
		});
	});

	$effect(() => {
		if (recording.phase !== "locked" || recorder === null) return;
		if (startedByClick || document.activeElement === microphone)
			recorder.focus({ preventScroll: true });
	});

	$effect(() => {
		if (recording.showing || !tookFocus) return;
		tookFocus = false;
		untrack(() => {
			const focused = document.activeElement;
			const focusIsFree =
				focused === document.body ||
				recorder?.contains(focused) ||
				bar?.contains(focused);
			if (focusIsFree) microphone?.focus({ preventScroll: true });
		});
	});

	$effect(() => {
		const covered = disabled || leaving || modalShowing();
		if (microphone === null || covered) return;
		return excludeFromSystemGestures(microphone);
	});

	onDestroy(() => {
		if (sharedKeeper) letGo();
		else {
			interrupt();
			keeper.destroy();
		}
		gesture.destroy();
		stopIgnoringEarlierPress();
	});
</script>

{#if microphoneShown}
	<ComposerVoiceMessageTrigger
		bind:ref={microphone}
		covered={recorderShown}
		recording={recording.showing}
		disabled={disabled && !engaged}
		handlers={microphoneHandlers}
	/>
{:else}
	{@render otherwise()}
{/if}

{#if recording.showing && microphone && icon}
	<VoiceRecordingBar
		bind:ref={bar}
		microphone={icon}
		diameter={microphone.offsetHeight}
		elapsedMs={recording.elapsedMs}
		locked={recording.phase === "locked"}
		full={recording.full}
		{adopted}
		dragPx={gesture.dragPx}
		onCancel={dismiss}
		ignoredPointerId={() => gesture.ignoredPointerId}
	/>
{/if}

{#if microphone && icon}
	<VoiceLockHint
		bind:this={lockHint}
		microphone={icon}
		diameter={microphone.offsetHeight}
		recording={recording.showing && !recording.full}
		locked={recording.phase === "locked"}
		sliding={gesture.sliding}
		risePx={gesture.risePx}
		progress={gesture.lockProgress}
	/>
{/if}

{#if recorderShown && microphone && icon}
	<VoiceRecorderCircle
		bind:this={circle}
		bind:ref={recorder}
		microphone={icon}
		diameter={microphone.offsetHeight}
		locked={recording.phase === "locked"}
		full={recording.full}
		sent={recording.ending === "sent"}
		{adopted}
		dragPx={recording.showing ? gesture.dragPx : dragPxAtEnd}
		loudness={() => recording.loudness}
		onSend={() => recording.send()}
		onExited={() => recording.exitFinished()}
		ignoredPointerId={() => gesture.ignoredPointerId}
	/>
{/if}

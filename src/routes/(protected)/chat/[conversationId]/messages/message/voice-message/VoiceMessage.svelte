<script lang="ts">
	import PauseIcon from "phosphor-svelte/lib/PauseIcon";
	import PlayIcon from "phosphor-svelte/lib/PlayIcon";
	import { untrack } from "svelte";

	import { t } from "#lib/i18n/index.ts";
	import { getTextDirection } from "#lib/i18n/locale-state.svelte.ts";
	import { LONG_PRESS_DURATION_MS } from "#lib/util/long-press.ts";
	import { observeIntersection } from "#lib/util/observe-intersection.ts";
	import type { AudioMessage } from "#lib/model/messaging/messages.ts";
	import {
		getVoiceRecordingKeeper,
		hasVoiceRecordingKeeper,
	} from "../../../message-composer/voice-message/voice-recording-keeper.svelte";
	import { getMessageContext, getMessageMetaContext } from "../context";
	import { mediaRenewal } from "../media-renewal";
	import MessageBubble from "../MessageBubble.svelte";
	import {
		type LoadedVoice,
		loadVoice,
		VoiceLoadError,
	} from "./voice-loading";
	import { voicePlayback } from "./voice-player.svelte";
	import {
		barCountFor,
		barHeights,
		bubbleWidthPx,
		formatVoiceLength,
		formatVoicePosition,
		playedBars,
		QUIETEST_BAR_PX,
	} from "./voice-shape";

	const TOUCH_SLOP_PX = 8;
	const KEYBOARD_STEP_SHARE = 0.05;
	const SHORTEST_KEYBOARD_STEP_MS = 1000;

	let {
		message,
		isOut,
		delivered,
	}: { message: AudioMessage["body"]; isOut: boolean; delivered: boolean } =
		$props();

	const row = $derived(getMessageContext()());
	const meta = $derived(getMessageMetaContext()());
	const renewMedia = mediaRenewal();
	const recording = hasVoiceRecordingKeeper()
		? getVoiceRecordingKeeper().recording
		: null;

	let voice = $state.raw<LoadedVoice | null>(null);
	let failed = $state(false);
	let seen = $state(false);
	let waveform = $state<HTMLElement | null>(null);
	let waveformWidth = $state(0);
	let renewed = false;
	let touch: { pointerId: number; x: number; y: number; at: number } | null =
		null;
	let scrubbing: number | null = null;

	const key = $derived(`${message.mediaId}`);
	const available = $derived(
		delivered && message.mediaId > 0 && message.url !== "",
	);
	const recordingUnderway = $derived(
		recording !== null && recording.phase !== "idle",
	);
	const playable = $derived(available && !recordingUnderway && !meta.clone);
	const declaredMs = $derived(
		message.length !== null && message.length > 0 ? message.length : null,
	);
	const lengthMs = $derived(voice?.durationMs ?? declaredMs ?? 0);
	const status = $derived(voicePlayback.statusOf(key));
	const positionMs = $derived(voicePlayback.positionOf(key));
	const active = $derived(status !== "rest");
	const count = $derived(barCountFor(waveformWidth));
	const heights = $derived(
		voice?.levels ? barHeights({ levels: voice.levels, count }) : null,
	);
	const played = $derived(
		active ? playedBars({ count, positionMs, lengthMs }) : count,
	);
	const waiting = $derived(heights === null && !failed && voice === null);
	const seekable = $derived(available && lengthMs > 0 && !meta.clone);

	$effect(() => voicePlayback.mount(key));

	$effect(() => {
		if (recordingUnderway && untrack(() => status) !== "rest")
			untrack(() => voicePlayback.pause());
	});

	$effect(() => {
		if (!seen || !available) return;
		void message.url;
		untrack(() => {
			load().catch((error: unknown) => {
				console.error("Failed to load a voice message", error);
			});
		});
	});

	async function load(): Promise<LoadedVoice> {
		const requested = {
			key,
			url: message.url,
			contentType: message.contentType,
		};
		try {
			const loaded = await loadVoice({
				...requested,
				keep: (kept) => voicePlayback.statusOf(kept) !== "rest",
			});
			if (requested.url === message.url) {
				voice = loaded;
				failed = false;
			}
			return loaded;
		} catch (error) {
			if (requested.url === message.url) failed = true;
			if (
				error instanceof VoiceLoadError &&
				error.remedy === "renew" &&
				renewMedia !== undefined &&
				!renewed
			) {
				renewed = true;
				await renewMedia();
			}
			throw error;
		}
	}

	function toggle(): void {
		if (status === "playing" || status === "loading") {
			voicePlayback.pause();
			return;
		}
		if (!playable) return;
		void voicePlayback.play({
			key,
			source: async () => (await load()).src,
		});
	}

	function keepFromRow(event: Event): void {
		event.preventDefault();
		event.stopPropagation();
	}

	function shareAt(clientX: number): number {
		if (waveform === null) return 0;
		const { left, width } = waveform.getBoundingClientRect();
		if (width === 0) return 0;
		const share = Math.min(Math.max((clientX - left) / width, 0), 1);
		return getTextDirection() === "rtl" ? 1 - share : share;
	}

	function seekTo(clientX: number): void {
		voicePlayback.seek({ key, positionMs: shareAt(clientX) * lengthMs });
	}

	function beginScrubbing(
		event: PointerEvent & { currentTarget: EventTarget & HTMLElement },
	): void {
		scrubbing = event.pointerId;
		voicePlayback.beginScrub(key);
		row.claimPointer?.(event);
		if (event.pointerType !== "touch")
			event.currentTarget.setPointerCapture(event.pointerId);
		seekTo(event.clientX);
	}

	function forgetPointer(): void {
		if (scrubbing !== null) voicePlayback.endScrub(key);
		touch = null;
		scrubbing = null;
	}

	const waveformHandlers = {
		onpointerdown: (
			event: PointerEvent & { currentTarget: EventTarget & HTMLElement },
		) => {
			forgetPointer();
			if (!seekable || !event.isPrimary || event.button !== 0) return;
			if (event.ctrlKey) return;
			if (event.pointerType === "mouse") {
				beginScrubbing(event);
				return;
			}
			touch = {
				pointerId: event.pointerId,
				x: event.clientX,
				y: event.clientY,
				at: event.timeStamp,
			};
		},
		onpointermove: (
			event: PointerEvent & { currentTarget: EventTarget & HTMLElement },
		) => {
			if (scrubbing === event.pointerId) {
				event.stopPropagation();
				seekTo(event.clientX);
				return;
			}
			if (touch?.pointerId !== event.pointerId) return;
			const across = Math.abs(event.clientX - touch.x);
			const along = Math.abs(event.clientY - touch.y);
			if (along >= TOUCH_SLOP_PX && along > across) {
				touch = null;
				return;
			}
			if (across < TOUCH_SLOP_PX || across < along) return;
			touch = null;
			event.stopPropagation();
			beginScrubbing(event);
		},
		onpointerup: (event: PointerEvent) => {
			if (
				touch?.pointerId === event.pointerId &&
				event.timeStamp - touch.at < LONG_PRESS_DURATION_MS
			)
				seekTo(event.clientX);
			forgetPointer();
		},
		onpointercancel: forgetPointer,
		oncontextmenu: forgetPointer,
		ondblclick: keepFromRow,
		onkeydowncapture: (event: KeyboardEvent) => {
			if (!seekable) return;
			const step = Math.max(
				lengthMs * KEYBOARD_STEP_SHARE,
				SHORTEST_KEYBOARD_STEP_MS,
			);
			const toward = getTextDirection() === "rtl" ? -1 : 1;
			const moves: Partial<Record<string, number>> = {
				ArrowRight: positionMs + step * toward,
				ArrowLeft: positionMs - step * toward,
				PageUp: positionMs + step,
				PageDown: positionMs - step,
				Home: 0,
				End: lengthMs,
			};
			const target = moves[event.key];
			if (target === undefined) return;
			event.preventDefault();
			event.stopPropagation();
			voicePlayback.seek({
				key,
				positionMs: Math.min(Math.max(target, 0), lengthMs),
			});
		},
	};

	const lengthText = $derived(formatVoiceLength(lengthMs));
	const timeText = $derived(
		active ? formatVoicePosition(positionMs) : lengthText,
	);
</script>

<MessageBubble
	tone="sent"
	inset="even"
	widthPx={bubbleWidthPx(declaredMs ?? lengthMs)}
>
	<div
		data-slot="voice-message"
		data-state={status}
		class="flex items-center gap-2"
		inert={meta.clone}
		use:observeIntersection={{
			handle: () => (seen = true),
			root: null,
			once: true,
		}}
	>
		<button
			type="button"
			data-slot="voice-message-play"
			class={[
				"grid size-10 shrink-0 place-items-center rounded-full bg-black select-none aria-disabled:opacity-50",
				{
					"text-message-bubble-in": !isOut,
					"text-message-bubble-out": isOut,
				},
			]}
			aria-label={status === "playing" || status === "loading"
				? t("chat.message.voice.a11y.pause")
				: t("chat.message.voice.a11y.play")}
			aria-disabled={!playable &&
				status !== "playing" &&
				status !== "loading"}
			onclick={toggle}
			ondblclick={keepFromRow}
		>
			{#if status === "playing" || status === "loading"}
				<PauseIcon weight="fill" class="size-4.5" />
			{:else}
				<PlayIcon weight="fill" class="size-4.5 -translate-x-1/20" />
			{/if}
		</button>
		<div class="flex min-w-0 flex-1 flex-col gap-1">
			<div
				bind:this={waveform}
				bind:clientWidth={waveformWidth}
				data-slot="voice-message-waveform"
				role="slider"
				tabindex="-1"
				aria-label={t("chat.message.voice.a11y.position")}
				aria-disabled={!seekable}
				aria-valuemin={0}
				aria-valuemax={Math.round(lengthMs / 1000)}
				aria-valuenow={Math.floor((active ? positionMs : 0) / 1000)}
				aria-valuetext={t("chat.message.voice.a11y.positionValue", {
					position: formatVoicePosition(active ? positionMs : 0),
					length: lengthText,
				})}
				class={[
					"flex h-5 touch-pan-y items-end gap-0.5 rounded-xs",
					{ "cursor-pointer": seekable },
				]}
				{...waveformHandlers}
			>
				{#each { length: count }, index (index)}
					<span
						class={[
							"w-0.75 shrink-0 rounded-full",
							{
								"bg-black/30": waiting || index >= played,
								"bg-black": !waiting && index < played,
							},
						]}
						style:height="{heights?.[index] ?? QUIETEST_BAR_PX}px"
					></span>
				{/each}
			</div>
			<span
				class="text-xs leading-none text-black/60 tabular-nums select-none"
			>
				{timeText}
			</span>
		</div>
	</div>
</MessageBubble>

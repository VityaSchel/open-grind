<script lang="ts">
	import CaretLeftIcon from "phosphor-svelte/lib/CaretLeftIcon";
	import type { Attachment } from "svelte/attachments";

	import { holdsFieldFocus } from "#lib/components/shared/holds-field-focus.ts";
	import { Button } from "#lib/components/ui/button/index.ts";
	import { t } from "#lib/i18n/index.ts";
	import { getTextDirection } from "#lib/i18n/locale-state.svelte.ts";
	import { appear, EXPO_OUT } from "#lib/util/appear.ts";
	import { formatStopwatch } from "./format-stopwatch";
	import { pressHandlers } from "./press";
	import { centerOf, recorderLook } from "./recorder-geometry";

	let {
		microphone,
		diameter,
		elapsedMs,
		locked,
		full,
		adopted,
		dragPx,
		onCancel,
		ignoredPointerId,
		ref = $bindable(null),
	}: {
		microphone: Element;
		diameter: number;
		elapsedMs: number;
		locked: boolean;
		full: boolean;
		adopted: boolean;
		dragPx: number;
		onCancel: () => void;
		ignoredPointerId: () => number | null;
		ref?: HTMLElement | null;
	} = $props();

	const FADE_MS = 150;
	const fading = { duration: () => FADE_MS, easing: EXPO_OUT };
	const arriving = {
		duration: (direction: "in" | "out") =>
			direction === "in" && adopted ? 0 : FADE_MS,
		easing: EXPO_OUT,
	};

	let microphoneInset = $state(0);
	const takenByRecorder = $derived(
		microphoneInset + dragPx + (diameter / 2) * recorderLook(dragPx).scale,
	);

	const measureMicrophoneInset: Attachment<HTMLElement> = (bar) => {
		const { left, right } = bar.getBoundingClientRect();
		const { x } = centerOf(microphone);
		microphoneInset = getTextDirection() === "rtl" ? x - left : right - x;
	};

	const cancelPress = pressHandlers({
		onPress: () => onCancel(),
		ignoredPointerId: () => ignoredPointerId(),
	});
</script>

<div
	bind:this={ref}
	data-slot="voice-recording-bar"
	role="group"
	aria-label={full
		? t("chat.composer.voiceMessage.a11y.stopped")
		: t("chat.composer.voiceMessage.a11y.recording")}
	class="absolute inset-0 flex flex-col justify-end overflow-hidden rounded-composer"
	transition:appear={arriving}
	{@attach measureMicrophoneInset}
	{@attach holdsFieldFocus}
>
	<div
		class="flex h-11 items-center ps-4"
		style:padding-inline-end="{takenByRecorder}px"
	>
		<span
			data-slot="voice-recording-dot"
			class={[
				"me-2 size-2 shrink-0 rounded-full",
				{ "bg-green-600": full, "recording-dot bg-red-600": !full },
			]}
			aria-hidden="true"
		></span>
		<span
			role="timer"
			class="shrink-0 text-sm leading-[calc(1.25rem*var(--text-scale,1))] font-bold tabular-nums"
		>
			{formatStopwatch(elapsedMs)}
		</span>
		<div
			class="faded-end mx-2 grid h-full min-w-0 flex-1 grid-cols-1 items-center overflow-hidden [--toward-end:90deg] *:mx-auto *:justify-self-start *:[grid-area:1/1] rtl:[--toward-end:-90deg]"
		>
			{#if locked}
				<div transition:appear={fading}>
					<Button
						variant="ghost"
						size="sm"
						class="touch-none px-4 text-primary hover:text-primary"
						{...cancelPress}
					>
						{t("common.actions.cancel")}
					</Button>
				</div>
			{:else}
				<div
					class="flex items-center gap-1 text-sm whitespace-nowrap text-muted-foreground"
					transition:appear={fading}
				>
					<CaretLeftIcon
						class="-mx-1 size-4 shrink-0 rtl:-scale-x-100"
					/>
					{t("chat.composer.voiceMessage.slideToCancel")}
				</div>
			{/if}
		</div>
	</div>
</div>

<style>
	.faded-end {
		--fade: linear-gradient(
			var(--toward-end),
			#000 max(calc(100% - 0.75rem), 50%),
			transparent
		);
		-webkit-mask-image: var(--fade);
		mask-image: var(--fade);
	}

	.recording-dot {
		animation: recording-dot 500ms linear infinite alternate;
	}

	@keyframes recording-dot {
		to {
			opacity: 0.4;
			scale: 0.9;
		}
	}

	@keyframes recording-dot-still {
		to {
			opacity: 0.4;
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.recording-dot {
			animation-name: recording-dot-still;
		}
	}
</style>

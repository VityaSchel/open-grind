<script lang="ts">
	import { Portal } from "bits-ui";
	import MicrophoneIcon from "phosphor-svelte/lib/MicrophoneIcon";
	import PaperPlaneRightIcon from "phosphor-svelte/lib/PaperPlaneRightIcon";
	import { untrack } from "svelte";
	import { prefersReducedMotion } from "svelte/motion";
	import type { Attachment } from "svelte/attachments";

	import { holdsFieldFocus } from "#lib/components/shared/holds-field-focus.ts";
	import { t } from "#lib/i18n/index.ts";
	import { getTextDirection } from "#lib/i18n/locale-state.svelte.ts";
	import { appear, EXPO_OUT } from "#lib/util/appear.ts";
	import { followsMicrophone } from "./follow-microphone";
	import { pressHandlers } from "./press";
	import { centerOf, recorderLook, SENT_SCALE } from "./recorder-geometry";
	import VoiceRipples from "./VoiceRipples.svelte";

	const GROW_MS = 88;
	const ENTER_MS = 300;
	const STEP_MS = 50;
	const EXIT_MS = 2 * STEP_MS;
	const ICON_FADE_MS = 400;
	const EASE_OUT = "cubic-bezier(0, 0, 0.58, 1)";
	const DECELERATE = "cubic-bezier(0.333333, 0.666667, 0.666667, 1)";
	const BOUNCE_SCALE = 0.9;
	const FULL_DRAG_DESATURATION = 18;

	let {
		microphone,
		diameter,
		locked,
		full,
		sent,
		adopted,
		dragPx,
		loudness,
		onSend,
		onExited,
		ignoredPointerId,
		ref = $bindable(null),
	}: {
		microphone: Element;
		diameter: number;
		locked: boolean;
		full: boolean;
		sent: boolean;
		adopted: boolean;
		dragPx: number;
		loudness: () => number;
		onSend: () => void;
		onExited: () => void;
		ignoredPointerId: () => number | null;
		ref?: HTMLElement | null;
	} = $props();

	let disc: HTMLElement | null = $state(null);
	let entered = $state(untrack(() => adopted));
	let center = $state(untrack(() => centerOf(microphone)));
	const look = $derived(recorderLook(dragPx));
	const iconFade = {
		duration: () => (sent ? EXIT_MS : ICON_FADE_MS),
		easing: EXPO_OUT,
	};
	const showsSend = $derived(locked && entered && !sent);
	const place = $derived(
		recorderPlace({ offsetPx: dragPx, scale: look.scale }),
	);

	function recorderPlace({
		offsetPx,
		scale,
	}: {
		offsetPx: number;
		scale: number;
	}) {
		const x = getTextDirection() === "rtl" ? offsetPx : -offsetPx;
		return { translate: `${x}px`, transform: `scale(${scale})` };
	}

	function restingColors(recorder: HTMLElement) {
		const style = getComputedStyle(recorder);
		return {
			idle: style.getPropertyValue("--muted-foreground"),
			recording: style.getPropertyValue("--primary-foreground"),
		};
	}

	const enter: Attachment<HTMLElement> = (recorder) =>
		untrack(() => {
			entered = true;
			if (adopted) return;
			const { idle, recording } = restingColors(recorder);
			recorder.animate(
				[{ color: idle, easing: EASE_OUT }, { color: recording }],
				{ duration: GROW_MS },
			);
			if (prefersReducedMotion.current) return;
			recorder.animate(
				[
					{ scale: 1 / look.scale },
					{ scale: 1, offset: 0.5 },
					{ scale: BOUNCE_SCALE, offset: 0.75 },
					{ scale: 1 },
				],
				{ duration: ENTER_MS, easing: DECELERATE },
			);
			if (dragPx === 0) return;
			const { translate } = recorderPlace({
				offsetPx: -dragPx,
				scale: 1,
			});
			recorder.animate(
				[{ translate, easing: EASE_OUT }, { translate: "0px" }],
				{ duration: GROW_MS, composite: "add" },
			);
		});

	const fillIn: Attachment<HTMLElement> = (fill) => {
		if (untrack(() => adopted)) return;
		fill.animate([{ opacity: 0, easing: EASE_OUT }, { opacity: 1 }], {
			duration: GROW_MS,
		});
	};

	export function glideHome() {
		if (ref === null || dragPx === 0 || prefersReducedMotion.current)
			return;
		const { translate } = recorderPlace({ offsetPx: dragPx, scale: 1 });
		ref.animate([{ translate, easing: EASE_OUT }, { translate: "0px" }], {
			duration: GROW_MS,
			composite: "add",
		});
		const scale = look.scale / recorderLook(0).scale;
		ref.animate([{ scale, easing: EASE_OUT }, { scale: 1 }], {
			duration: GROW_MS,
		});
	}

	function exit(recorder: HTMLElement) {
		const expandMs = prefersReducedMotion.current ? 0 : STEP_MS;
		const collapse = { duration: STEP_MS, delay: expandMs } as const;
		const { idle, recording } = restingColors(recorder);
		disc?.animate([{ opacity: 1, easing: EASE_OUT }, { opacity: 0 }], {
			...collapse,
			fill: "forwards",
		});
		const uncolor = recorder.animate(
			[{ color: recording, easing: EASE_OUT }, { color: idle }],
			{ ...collapse, fill: "forwards" },
		);
		uncolor.onfinish = () => {
			uncolor.onfinish = null;
			onExited();
		};
		if (prefersReducedMotion.current) return;
		recorder.animate(
			[
				{ ...place, easing: EASE_OUT },
				{
					...recorderPlace({ offsetPx: dragPx, scale: SENT_SCALE }),
					easing: EASE_OUT,
				},
				recorderPlace({ offsetPx: 0, scale: 1 }),
			],
			{ duration: EXIT_MS, fill: "forwards" },
		);
	}

	const follow = followsMicrophone({
		microphone: () => microphone,
		onMove: (moved) => (center = moved),
	});

	$effect(() => {
		const recorder = ref;
		if (sent && recorder) untrack(() => exit(recorder));
	});

	const sendPress = pressHandlers({
		onPress: () => onSend(),
		ignoredPointerId: () => ignoredPointerId(),
	});
</script>

<Portal>
	<div
		class="fixed top-0 left-0 z-40 split:z-51"
		style:transform="translate({center.x}px, {center.y}px)"
	>
		<button
			bind:this={ref}
			type="button"
			data-slot="voice-recorder"
			class={[
				"absolute grid touch-none place-items-center rounded-full text-primary-foreground",
				{
					"pointer-events-none": !showsSend,
					"cursor-pointer": showsSend,
				},
			]}
			style:width="{diameter}px"
			style:height="{diameter}px"
			style:inset-inline-start="{-diameter / 2}px"
			style:top="{-diameter / 2}px"
			style:translate={place.translate}
			style:transform={place.transform}
			aria-label={locked
				? t("chat.composer.voiceMessage.a11y.send")
				: undefined}
			aria-hidden={locked && !sent ? undefined : true}
			tabindex={locked && !sent ? undefined : -1}
			onkeydown={(event) => {
				if (event.repeat) event.preventDefault();
			}}
			{...sendPress}
			{@attach holdsFieldFocus}
			{@attach enter}
			{@attach follow}
		>
			<VoiceRipples
				{diameter}
				{loudness}
				drag={look.drag}
				leaving={sent || full}
				grown={adopted}
			/>
			<span
				bind:this={disc}
				data-slot="voice-recorder-disc"
				class="recorder-disc absolute inset-0 rounded-full"
				style:--desaturation="{look.drag * FULL_DRAG_DESATURATION}%"
				{@attach fillIn}
			></span>
			{#if showsSend}
				<span class="absolute" transition:appear={iconFade}>
					<PaperPlaneRightIcon weight="fill" class="size-5" />
				</span>
			{:else}
				<span class="absolute" transition:appear={iconFade}>
					<MicrophoneIcon weight="fill" class="size-5" />
				</span>
			{/if}
		</button>
	</div>
</Portal>

<style>
	.recorder-disc {
		background-color: color-mix(
			in oklab,
			oklab(0.865 0 0) var(--desaturation),
			var(--primary)
		);
	}
</style>

<script lang="ts">
	import { Portal } from "bits-ui";
	import CaretUpIcon from "phosphor-svelte/lib/CaretUpIcon";
	import { untrack } from "svelte";
	import { cubicOut } from "svelte/easing";
	import { prefersReducedMotion, Tween } from "svelte/motion";

	import { appear, CUBIC_OUT } from "#lib/util/appear.ts";
	import { followsMicrophone } from "./follow-microphone";
	import { centerOf, RECORDING_SCALE } from "./recorder-geometry";
	import VoiceLockIcon from "./VoiceLockIcon.svelte";

	const LOCKED_MS = 1000;
	const CLOSE_MS = 150;
	const POP_MS = 250;
	const OPEN_HEIGHT = 52;
	const LOCKED_HEIGHT = 32;
	const GAP = 12;
	const SCREEN_EDGE = 8;

	let {
		microphone,
		diameter,
		recording,
		locked,
		sliding,
		risePx,
		progress,
	}: {
		microphone: Element;
		diameter: number;
		recording: boolean;
		locked: boolean;
		sliding: boolean;
		risePx: number;
		progress: number;
	} = $props();

	const pop = {
		duration: () => POP_MS,
		easing: CUBIC_OUT,
		hidden: () =>
			prefersReducedMotion.current
				? { opacity: 0 }
				: { opacity: 0, scale: 0.5 },
	};
	const closing = new Tween(0, { easing: cubicOut });

	let center = $state(untrack(() => centerOf(microphone)));
	let opened = $state(false);
	let confirmed = $state(false);

	const shown = $derived(
		recording && (locked ? opened && !confirmed : !sliding),
	);
	const height = $derived(
		OPEN_HEIGHT - (OPEN_HEIGHT - LOCKED_HEIGHT) * closing.current,
	);

	const top = $derived((diameter / 2) * RECORDING_SCALE + GAP + OPEN_HEIGHT);

	const y = $derived(
		center.y - Math.min(risePx, Math.max(center.y - top - SCREEN_EDGE, 0)),
	);

	export function showing(): boolean {
		return shown;
	}

	$effect.pre(() => {
		if (!recording) {
			opened = false;
			return;
		}
		if (!locked) opened = true;
		const closes =
			locked && untrack(() => opened) && !prefersReducedMotion.current;
		void closing.set(locked ? 1 : progress, {
			duration: closes ? CLOSE_MS : 0,
		});
	});

	$effect(() => {
		if (!recording || !locked) return;
		const timer = setTimeout(() => (confirmed = true), LOCKED_MS);
		return () => {
			clearTimeout(timer);
			confirmed = false;
		};
	});

	const follow = followsMicrophone({
		microphone: () => microphone,
		onMove: (moved) => (center = moved),
	});
</script>

<Portal>
	{#if shown}
		<div
			class="pointer-events-none fixed top-0 left-0 z-41 split:z-52"
			style:transform="translate({center.x}px, {y}px)"
			aria-hidden="true"
			{@attach follow}
		>
			<div
				data-slot="voice-lock-hint"
				data-state={locked ? "locked" : "unlocked"}
				class="absolute left-0 w-8 -translate-x-1/2 overflow-hidden rounded-full bg-popover text-popover-foreground shadow-lg ring-1 ring-foreground/5 dark:ring-foreground/10"
				style:top="{-top}px"
				style:height="{height}px"
				transition:appear={pop}
			>
				<div class="grid size-8 place-items-center">
					<VoiceLockIcon openness={1 - closing.current} />
				</div>
				<CaretUpIcon
					weight="bold"
					class="absolute inset-x-0 top-8 mx-auto size-3 text-muted-foreground"
					style="opacity: {Math.max(1 - 2 * closing.current, 0)}"
				/>
			</div>
		</div>
	{/if}
</Portal>

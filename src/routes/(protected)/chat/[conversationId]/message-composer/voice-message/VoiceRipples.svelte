<script lang="ts">
	import { untrack } from "svelte";
	import { prefersReducedMotion } from "svelte/motion";
	import type { Attachment } from "svelte/attachments";

	import {
		GROW_MS,
		INNER_RIPPLE,
		LEAVE_MS,
		OUTER_RIPPLE,
		type Ripple,
		ripplePresence,
		rippleStepMs,
		UNITS_PER_RADIUS,
		VoiceRipples,
	} from "./voice-ripples";

	const VIEW_BOX = [
		-UNITS_PER_RADIUS,
		-UNITS_PER_RADIUS,
		2 * UNITS_PER_RADIUS,
		2 * UNITS_PER_RADIUS,
	].join(" ");

	let {
		diameter,
		loudness,
		drag,
		leaving,
		grown,
	}: {
		diameter: number;
		loudness: () => number;
		drag: number;
		leaving: boolean;
		grown: boolean;
	} = $props();

	let outer: SVGPathElement | null = $state(null);
	let inner: SVGPathElement | null = $state(null);

	function draw({
		path,
		ripple,
		presence,
	}: {
		path: SVGPathElement | null;
		ripple: Ripple;
		presence: number;
	}) {
		const scale = (ripple.scale * presence).toFixed(4);
		path?.setAttribute("d", ripple.path);
		path?.setAttribute("transform", `scale(${scale})`);
	}

	const animate: Attachment = () => {
		if (untrack(() => leaving)) return;
		const ripples = new VoiceRipples({ random: Math.random });
		let previous = performance.now();
		let shownMs = untrack(() => grown) ? GROW_MS : 0;
		let leavingMs = 0;

		function step(now: number) {
			const elapsedMs = rippleStepMs(now - previous);
			previous = now;
			if (leaving || leavingMs > 0) {
				leavingMs += elapsedMs;
			} else {
				shownMs += elapsedMs;
				ripples.advance({ elapsedMs, loudness: loudness() });
			}
			const presence = ripplePresence({ shownMs, leavingMs, drag });
			draw({ path: outer, ripple: ripples.outer, presence });
			draw({ path: inner, ripple: ripples.inner, presence });
			if (leavingMs < LEAVE_MS) frame = requestAnimationFrame(step);
		}

		let frame = requestAnimationFrame(step);
		return () => cancelAnimationFrame(frame);
	};
</script>

{#if !prefersReducedMotion.current}
	<svg
		data-slot="voice-ripples"
		aria-hidden="true"
		class="pointer-events-none absolute top-1/2 left-1/2 -translate-1/2 overflow-visible fill-primary"
		width={diameter}
		height={diameter}
		viewBox={VIEW_BOX}
		{@attach animate}
	>
		<path bind:this={outer} fill-opacity={OUTER_RIPPLE.opacity} />
		<path bind:this={inner} fill-opacity={INNER_RIPPLE.opacity} />
	</svg>
{/if}

<script lang="ts">
	import type { Attachment } from "svelte/attachments";

	import { FLOATING_CHIP_FLY } from "#lib/components/shared/floating-chip.ts";
	import { Button } from "#lib/components/ui/button/index.ts";
	import { t } from "#lib/i18n/index.ts";
	import { fly } from "#lib/util/reduced-motion.ts";
	import type { RightNowPostState } from "../right-now-post-state.svelte";
	import { formatTimeLeft } from "./time-left";

	let {
		ownPost,
		compact = false,
		onjoin,
		onopen,
		ref = $bindable(null),
		onendclearance,
	}: {
		ownPost: RightNowPostState;
		compact?: boolean;
		onjoin: () => void;
		onopen: () => void;
		ref?: HTMLElement | null;
		onendclearance?: (px: number) => void;
	} = $props();

	const END_CLEARANCE_GAP_PX = 8;

	const measureEndClearance: Attachment<HTMLElement> = (pill) => {
		const parent = pill.offsetParent;
		const measure = () => {
			if (!(parent instanceof HTMLElement)) return;
			const fromEnd =
				getComputedStyle(pill).direction === "rtl"
					? pill.offsetLeft + pill.offsetWidth
					: parent.clientWidth - pill.offsetLeft;
			onendclearance?.(fromEnd + END_CLEARANCE_GAP_PX);
		};
		const observer = new ResizeObserver(measure);
		observer.observe(pill);
		if (parent instanceof HTMLElement) observer.observe(parent);
		return () => {
			observer.disconnect();
			onendclearance?.(0);
		};
	};

	const RING_RADIUS = 9;
	const RING_LENGTH = 2 * Math.PI * RING_RADIUS;
	const DEFAULT_LIFETIME_MS = 60 * 60_000;

	const running = $derived(ownPost.status !== "none");
	const off = $derived(ownPost.status === "off");
	const exhausted = $derived(ownPost.freePostsLeft === 0);
	const unknown = $derived(
		ownPost.post === null &&
			ownPost.freePostsLeft === null &&
			ownPost.loading,
	);
	const timeLeft = $derived(formatTimeLeft({ ms: ownPost.timeLeftMs }));
	const lifetimeMs = $derived.by(() => {
		const posted = ownPost.post?.posted ?? null;
		const expiration = ownPost.post?.expiration ?? null;
		if (posted === null || expiration === null || expiration <= posted)
			return DEFAULT_LIFETIME_MS;
		return expiration - posted;
	});
	const remaining = $derived(
		Math.min(1, Math.max(0, ownPost.timeLeftMs / lifetimeMs)),
	);
	const allowance = $derived.by(() => {
		const left = ownPost.freePostsLeft;
		if (typeof left !== "number") return null;
		return left === 0
			? t("browse.rightNow.join.allowanceNone")
			: t("browse.rightNow.join.allowance", { count: left });
	});
	const joinLabel = $derived(
		allowance === null
			? t("browse.rightNow.join.label")
			: t("browse.rightNow.join.a11y.withAllowance", { allowance }),
	);
	const runningLabel = $derived(
		off
			? t("browse.rightNow.join.running.a11y.off", { time: timeLeft })
			: t("browse.rightNow.join.running.a11y.active", { time: timeLeft }),
	);
	const [runningHeadline, runningDetail] = $derived(
		(off
			? t("browse.rightNow.join.running.off", { time: timeLeft })
			: t("browse.rightNow.join.running.active", { time: timeLeft })
		).split(" · "),
	);
</script>

{#if !unknown}
	<div
		data-slot="join-button"
		class={[
			"absolute end-[max(var(--spacing)*4,calc(50%-var(--spacing)*80+var(--spacing)*4))] bottom-nav-clear z-10 max-w-[min(calc(50%-var(--spacing)*11),var(--spacing)*69)]",
			{ "floating-chip": running },
		]}
		transition:fly={FLOATING_CHIP_FLY}
		{@attach measureEndClearance}
	>
		{#if running}
			<Button
				bind:ref
				variant="outline"
				size="lg"
				aria-label={runningLabel}
				class={[
					"max-w-full ps-2.5 shadow-sm",
					{ "max-sm:pe-2.5": compact },
				]}
				onclick={onopen}
			>
				<svg
					data-slot="join-button-ring"
					viewBox="0 0 24 24"
					class="size-6 -rotate-90"
					aria-hidden="true"
				>
					<circle
						cx="12"
						cy="12"
						r={RING_RADIUS}
						fill="none"
						stroke-width="3"
						class="stroke-muted"
					/>
					<circle
						data-slot="join-button-ring-progress"
						cx="12"
						cy="12"
						r={RING_RADIUS}
						fill="none"
						stroke-width="3"
						stroke-linecap="round"
						stroke-dasharray={RING_LENGTH}
						stroke-dashoffset={RING_LENGTH * (1 - remaining)}
						class={{
							"stroke-primary": !off,
							"stroke-muted-foreground": off,
						}}
					/>
				</svg>
				<span
					data-slot="join-button-time"
					class={[
						"flex min-w-0 flex-col items-center leading-tight tabular-nums",
						{ "max-sm:hidden": compact },
					]}
				>
					{#if runningDetail === undefined}
						<span class="line-clamp-2 whitespace-normal">
							{runningHeadline}
						</span>
					{:else}
						<span class="max-w-full truncate">
							{runningHeadline}
						</span>
						<span
							class="max-w-full truncate text-xs/tight font-normal"
						>
							{runningDetail}
						</span>
					{/if}
				</span>
			</Button>
		{:else}
			<Button
				bind:ref
				size="lg"
				class="max-w-full gap-0 px-2.5 shadow-sm"
				disabled={exhausted || ownPost.joining}
				aria-label={exhausted
					? t("browse.rightNow.join.a11y.exhausted", {
							allowance:
								allowance ??
								t("browse.rightNow.join.allowanceNone"),
						})
					: joinLabel}
				onclick={onjoin}
			>
				<span aria-hidden="true" class="w-2.5 shrink"></span>
				<span
					class="flex min-w-0 shrink-[0.001] flex-col items-center leading-tight"
				>
					<span
						data-slot="join-button-label"
						class="max-w-full truncate"
					>
						{t("browse.rightNow.join.label")}
					</span>
					{#if allowance !== null}
						<span
							data-slot="join-button-allowance"
							class={[
								"max-w-full truncate text-xs/tight font-normal",
								{ "max-sm:hidden": compact },
							]}
						>
							{allowance}
						</span>
					{/if}
				</span>
				<span aria-hidden="true" class="w-2.5 shrink"></span>
			</Button>
		{/if}
	</div>
{/if}

<script lang="ts">
	import LockIcon from "phosphor-svelte/lib/LockIcon";

	import { cn } from "#lib/util/utils.ts";

	let {
		class: className,
		size = "md",
		children,
	}: {
		class: import("svelte/elements").ClassValue;
		size?: "sm" | "md";
		children?: import("svelte").Snippet;
	} = $props();
</script>

<div
	class={cn(
		"flex size-full items-center justify-center rounded-xl bg-card-foreground/10",
		className,
	)}
>
	<LockIcon
		weight="fill"
		class={[
			"aspect-square h-auto",
			{ "w-6 shrink-0": size === "sm", "w-1/6": size === "md" },
		]}
		color="var(--color-neutral-600)"
	/>
	{@render children?.()}
</div>

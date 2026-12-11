<script lang="ts" module>
	import { currentPlatform } from "#lib/platform/os.ts";

	function usesBackdropFilter(): boolean {
		switch (currentPlatform()) {
			case "macos":
				return true;
			case "android":
			case "ios":
			case "linux":
			case "windows":
				return false;
		}
	}
</script>

<script lang="ts">
	let {
		src,
		shape,
		light = false,
		class: className,
		photoClass,
	}: {
		src: string | null;
		shape: "pill" | "circle";
		light?: boolean;
		class?: import("svelte/elements").ClassValue;
		photoClass?: import("svelte/elements").ClassValue;
	} = $props();
</script>

{#if src !== null}
	{@const native = usesBackdropFilter()}
	<span
		aria-hidden="true"
		class={[
			"pointer-events-none absolute -z-1 overflow-hidden rounded-[inherit]",
			{
				"backdrop-filter-(--bd-chip)": native && !light,
				"backdrop-filter-(--bd-veil)": native && light,
			},
			className,
		]}
	>
		{#if !native}
			<span
				class={[
					"photo-blur absolute inset-0 overflow-hidden",
					{
						"filter-(--photo-blur-pill)": shape === "pill",
						"filter-(--photo-blur-circle)":
							shape === "circle" && !light,
						"filter-(--photo-blur-circle-light)":
							shape === "circle" && light,
					},
				]}
			>
				<img
					{src}
					alt=""
					draggable="false"
					class={[
						"absolute size-[100cqw] max-w-none object-cover",
						photoClass,
					]}
				/>
			</span>
		{/if}
	</span>
{/if}

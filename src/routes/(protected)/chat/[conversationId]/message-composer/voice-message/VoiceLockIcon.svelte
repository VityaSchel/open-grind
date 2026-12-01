<script lang="ts">
	const LIFT = 44;

	let { openness }: { openness: number } = $props();

	const arch = $derived(80 - LIFT * Math.min(2 * openness, 1));
</script>

<svg viewBox="0 0 256 256" class="size-4 overflow-visible" fill="none">
	<rect x="40" y="104" width="176" height="128" rx="24" fill="currentColor" />
	<path
		d="M84 116V{arch}a44 44 0 0 1 88 0v20"
		stroke="currentColor"
		stroke-width="24"
		stroke-linecap="round"
	/>
</svg>

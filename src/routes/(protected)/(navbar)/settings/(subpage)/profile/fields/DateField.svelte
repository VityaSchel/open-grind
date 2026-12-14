<script lang="ts">
	import CaretUpDownIcon from "phosphor-svelte/lib/CaretUpDownIcon";

	import Field from "#lib/components/fields/Field.svelte";
	import { Input } from "#lib/components/ui/input/index.ts";
	import { currentPlatform } from "#lib/platform/os.ts";

	let {
		label,
		value = $bindable(),
	}: { label: string; value: number | null } = $props();

	function toInput(ms: number | null) {
		if (ms === null) return "";
		const date = new Date(ms);
		const month = String(date.getMonth() + 1).padStart(2, "0");
		const day = String(date.getDate()).padStart(2, "0");
		return `${date.getFullYear()}-${month}-${day}`;
	}

	function fromInput(text: string) {
		if (text === "") return null;
		const [year, month, day] = text.split("-").map(Number);
		if (!year || !month || !day) return null;
		return new Date(year, month - 1, day).getTime();
	}

	const today = toInput(Date.now());
	const replacesNativeArrow = currentPlatform() === "android";
	const shrinksNativeControl = currentPlatform() === "ios";
</script>

<Field {label}>
	{#snippet control({ id })}
		<div class={["relative", { "own-arrow": replacesNativeArrow }]}>
			<Input
				{id}
				type="date"
				max={today}
				class={{
					"peer appearance-none pe-9": replacesNativeArrow,
					"native-date appearance-none": shrinksNativeControl,
				}}
				bind:value={
					() => toInput(value),
					(newValue: string) => (value = fromInput(newValue))
				}
			/>
			{#if replacesNativeArrow}
				<CaretUpDownIcon
					class="pointer-events-none absolute end-3.25 top-1/2 size-4 -translate-y-1/2 opacity-60 peer-disabled:opacity-30"
				/>
			{/if}
		</div>
	{/snippet}
</Field>

<style>
	.own-arrow :global(input::-webkit-calendar-picker-indicator) {
		display: none;
	}

	:global(input.native-date::-webkit-date-and-time-value) {
		text-align: start;
	}
</style>

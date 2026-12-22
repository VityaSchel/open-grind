<script lang="ts">
	const PILL_DEVIATIONS = [24, 40];
	const CIRCLE_TILE_REACHES = [1, 2];
</script>

<svg aria-hidden="true" class="pointer-events-none absolute size-0">
	{#each PILL_DEVIATIONS as deviation (deviation)}
		<filter
			id="photo-blur-pill-{deviation}"
			x="0"
			y="0"
			width="1"
			height="1"
			color-interpolation-filters="sRGB"
		>
			<feGaussianBlur stdDeviation={deviation} />
			<feComponentTransfer>
				<feFuncA type="table" tableValues="1 1" />
			</feComponentTransfer>
		</filter>
	{/each}
	{#each CIRCLE_TILE_REACHES as reach (reach)}
		<filter
			id="photo-blur-tile-{reach}"
			x={-reach}
			y={-reach}
			width={2 * reach + 1}
			height={2 * reach + 1}
			primitiveUnits="objectBoundingBox"
			color-interpolation-filters="sRGB"
		>
			<feOffset x="0" y="0" width="1" height="1" result="box" />
			<feTile in="box" />
		</filter>
	{/each}
</svg>

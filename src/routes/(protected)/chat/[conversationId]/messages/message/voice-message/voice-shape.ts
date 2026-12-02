export const BAR_PX = 3;
export const BAR_GAP_PX = 2;
export const QUIETEST_BAR_PX = 3;
export const LOUDEST_BAR_PX = 20;
export const WAVEFORM_LEVELS = 96;

const SHORTEST_WIDTH_PX = 160;
const WIDTH_GROWTH_PX = 130;
const FULL_WIDTH_FROM_MS = 30_000;

export function bubbleWidthPx(lengthMs: number): number {
	const share = Math.min(Math.max(lengthMs, 0) / FULL_WIDTH_FROM_MS, 1);
	return Math.round(SHORTEST_WIDTH_PX + WIDTH_GROWTH_PX * Math.sqrt(share));
}

export function barCountFor(widthPx: number): number {
	return Math.max(
		Math.floor((widthPx + BAR_GAP_PX) / (BAR_PX + BAR_GAP_PX)),
		1,
	);
}

function clock(totalSeconds: number): string {
	const seconds = String(totalSeconds % 60).padStart(2, "0");
	return `${Math.floor(totalSeconds / 60)}:${seconds}`;
}

export function formatVoiceLength(lengthMs: number): string {
	return clock(Math.round(Math.max(lengthMs, 0) / 1000));
}

export function formatVoicePosition(positionMs: number): string {
	return clock(Math.floor(Math.max(positionMs, 0) / 1000));
}

export function waveformLevels(
	samples: Float32Array,
	levels = WAVEFORM_LEVELS,
): number[] {
	const loudness = Array.from({ length: levels }, (_, level) => {
		const from = Math.floor((level * samples.length) / levels);
		const to = Math.floor(((level + 1) * samples.length) / levels);
		let squares = 0;
		for (let index = from; index < to; index++)
			squares += samples[index]! ** 2;
		return to > from ? Math.sqrt(squares / (to - from)) : 0;
	});
	const loudest = Math.max(...loudness);
	return loudness.map((value) => (loudest > 0 ? value / loudest : 0));
}

export function barHeights({
	levels,
	count,
}: {
	levels: readonly number[];
	count: number;
}): number[] {
	return Array.from({ length: count }, (_, bar) => {
		const from = Math.floor((bar * levels.length) / count);
		const to = Math.max(
			Math.floor(((bar + 1) * levels.length) / count),
			from + 1,
		);
		const level = Math.max(...levels.slice(from, to), 0);
		return Math.round(
			QUIETEST_BAR_PX + level * (LOUDEST_BAR_PX - QUIETEST_BAR_PX),
		);
	});
}

export function playedBars({
	count,
	positionMs,
	lengthMs,
}: {
	count: number;
	positionMs: number;
	lengthMs: number;
}): number {
	if (lengthMs <= 0) return 0;
	const share = Math.min(Math.max(positionMs / lengthMs, 0), 1);
	return Math.floor(share * count);
}

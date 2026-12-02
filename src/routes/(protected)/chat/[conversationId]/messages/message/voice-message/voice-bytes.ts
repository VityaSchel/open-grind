export const LONGEST_VOICE_MS = 120_000;

const ADTS_HEADER_BYTES = 7;
const SAMPLES_PER_BLOCK = 1024;
const ADTS_SAMPLE_RATES = [
	96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000,
	12_000, 11_025, 8000, 7350,
];

export function adtsPrefix({
	bytes,
	longestMs,
}: {
	bytes: Uint8Array<ArrayBuffer>;
	longestMs: number;
}): { bytes: Uint8Array<ArrayBuffer>; lengthMs: number } | null {
	let offset = 0;
	let lengthMs = 0;
	while (offset + ADTS_HEADER_BYTES <= bytes.length) {
		const header = bytes.subarray(offset, offset + ADTS_HEADER_BYTES);
		if (header[0] !== 0xff || (header[1]! & 0xf6) !== 0xf0) break;
		const rate = ADTS_SAMPLE_RATES[(header[2]! >> 2) & 0x0f];
		const frameBytes =
			((header[3]! & 0x03) << 11) | (header[4]! << 3) | (header[5]! >> 5);
		const blocks = (header[6]! & 0x03) + 1;
		if (rate === undefined || frameBytes < ADTS_HEADER_BYTES) break;
		if (offset + frameBytes > bytes.length) break;
		const frameMs = (blocks * SAMPLES_PER_BLOCK * 1000) / rate;
		if (lengthMs + frameMs > longestMs) break;
		lengthMs += frameMs;
		offset += frameBytes;
	}
	return offset === 0 ? null : { bytes: bytes.subarray(0, offset), lengthMs };
}

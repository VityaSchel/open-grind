const SIXTEEN_KHZ = 8;
const AAC_LC_PROFILE = 0x40;
const MONO = 0x40;
const VARIABLE_BITRATE_HIGH = 0x1f;
const VARIABLE_BITRATE_LOW = 0xfc;
const CRC = [0xab, 0xcd];

export const FRAME_MS = 64;

export function adtsFrame({
	payload = [0x21, 0x10, 0x04],
	crc = false,
	rateIndex = SIXTEEN_KHZ,
	blocks = 1,
	frameBytes,
}: {
	payload?: number[];
	crc?: boolean;
	rateIndex?: number;
	blocks?: number;
	frameBytes?: number;
} = {}): number[] {
	const body = [...(crc ? CRC : []), ...payload];
	const length = frameBytes ?? 7 + body.length;
	return [
		0xff,
		crc ? 0xf0 : 0xf1,
		AAC_LC_PROFILE | (rateIndex << 2),
		MONO | ((length >> 11) & 0x03),
		(length >> 3) & 0xff,
		((length & 0x07) << 5) | VARIABLE_BITRATE_HIGH,
		VARIABLE_BITRATE_LOW | (blocks - 1),
		...body,
	];
}

export function repeated(count: number, frame = adtsFrame()): number[][] {
	return Array.from({ length: count }, () => frame);
}

export function adtsBytes(...frames: number[][]): Uint8Array<ArrayBuffer> {
	return new Uint8Array(frames.flat());
}

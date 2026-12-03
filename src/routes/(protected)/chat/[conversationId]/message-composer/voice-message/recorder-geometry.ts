import { CANCEL_TRAVEL_PX } from "./voice-drag";

export const RECORDING_SCALE = 1.5;
const CANCEL_SCALE = 1.1;
export const SENT_SCALE = 1.65;

export function recorderLook(dragPx: number) {
	const drag = dragPx / CANCEL_TRAVEL_PX;
	return {
		drag,
		scale: RECORDING_SCALE - (RECORDING_SCALE - CANCEL_SCALE) * drag,
	};
}

export function centerOf(element: Element): { x: number; y: number } {
	const { left, top, width, height } = element.getBoundingClientRect();
	return { x: left + width / 2, y: top + height / 2 };
}

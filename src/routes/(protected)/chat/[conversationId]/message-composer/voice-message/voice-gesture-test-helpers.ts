import { onTestFinished, vi } from "vitest";

import { HOLD_MS, VoiceGesture } from "./voice-gesture.svelte";

const LANDING = { x: 350, y: 700 };

type Finger = {
	pointerId?: number;
	pointerType?: string;
	isPrimary?: boolean;
	button?: number;
	buttons?: number;
	ctrlKey?: boolean;
	timeStamp?: number;
};

type Offset = { dx?: number; dy?: number };

export function setup({
	direction = "ltr",
	onHold,
}: {
	direction?: "ltr" | "rtl";
	onHold?: (gesture: VoiceGesture) => void;
} = {}) {
	const calls: string[] = [];
	const seen: Record<string, { dragPx: number; ignored: number | null }> = {};
	const note = (call: string) => {
		calls.push(call);
		seen[call] = {
			dragPx: gesture.dragPx,
			ignored: gesture.ignoredPointerId,
		};
	};
	const state = { enabled: true };
	const gesture: VoiceGesture = new VoiceGesture({
		onTap: () => note("tap"),
		onHold: () => {
			note("hold");
			onHold?.(gesture);
		},
		onRelease: () => note("release"),
		onLock: () => note("lock"),
		onCancel: () => note("cancel"),
		onInterrupted: () => note("interrupted"),
		enabled: () => state.enabled,
		direction: () => direction,
	});
	const mic = document.createElement("button");
	const capture = vi.fn();
	mic.setPointerCapture = capture;
	for (const [name, handler] of Object.entries(gesture.handlers))
		mic.addEventListener(name.slice(2), handler as EventListener);
	document.body.append(mic);
	onTestFinished(() => {
		gesture.destroy();
		mic.remove();
	});
	return { gesture, calls, seen, state, mic, capture };
}

export function fire({
	type,
	target,
	dx = 0,
	dy = 0,
	pointerId = 1,
	pointerType = "touch",
	isPrimary = pointerId === 1,
	button = type === "pointermove" ? -1 : 0,
	buttons = type === "pointerup" ? 0 : 1,
	ctrlKey = false,
	timeStamp = Date.now(),
}: Finger & Offset & { type: string; target: EventTarget }): void {
	const event = new MouseEvent(type, {
		bubbles: true,
		cancelable: true,
		button,
		buttons,
		ctrlKey,
		clientX: LANDING.x + dx,
		clientY: LANDING.y + dy,
	});
	Object.assign(event, { pointerId, pointerType, isPrimary });
	Object.defineProperty(event, "timeStamp", { value: timeStamp });
	target.dispatchEvent(event);
}

export function fingerOn(target: EventTarget, finger: Finger = {}) {
	const firing =
		(type: string) =>
		(offset: Offset = {}) =>
			fire({ type, target, ...offset, ...finger });
	return {
		down: firing("pointerdown"),
		move: firing("pointermove"),
		up: firing("pointerup"),
		cancel: firing("pointercancel"),
	};
}

export function click(
	target: EventTarget,
	{ detail, pointerType }: { detail: number; pointerType?: string },
): void {
	const event = new MouseEvent("click", { bubbles: true, detail });
	if (pointerType !== undefined) Object.assign(event, { pointerType });
	target.dispatchEvent(event);
}

export function held(
	options: Parameters<typeof setup>[0] = {},
	finger: Finger = {},
) {
	const harness = setup(options);
	const thumb = fingerOn(harness.mic, finger);
	thumb.down();
	vi.advanceTimersByTime(HOLD_MS);
	harness.calls.length = 0;
	return { ...harness, thumb };
}

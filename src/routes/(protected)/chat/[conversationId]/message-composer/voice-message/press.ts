import { softKeyboardVisibility } from "#lib/platform/native-insets.ts";
import { currentPlatform } from "#lib/platform/os.ts";
import { typesText } from "#lib/util/text-entry.ts";

export const TAP_SLOP_PX = 12;
export const CLICK_ECHO_MS = 500;

type Point = { x: number; y: number };

export type ElementPointerEvent = PointerEvent & {
	currentTarget: EventTarget & HTMLElement;
};

function ctrlMakesSecondaryClick(): boolean {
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

export function isPrimaryPress({ button, ctrlKey }: PointerEvent): boolean {
	return button === 0 && !(ctrlKey && ctrlMakesSecondaryClick());
}

export class PointerlessClicks {
	#echo: ReturnType<typeof setTimeout> | undefined;

	expectEcho(): void {
		clearTimeout(this.#echo);
		this.#echo = setTimeout(() => {
			this.#echo = undefined;
		}, CLICK_ECHO_MS);
	}

	accepts(event: MouseEvent): boolean {
		if (this.#echo !== undefined) return false;
		return (
			event.detail === 0 ||
			("pointerType" in event && event.pointerType === "")
		);
	}

	destroy(): void {
		clearTimeout(this.#echo);
		this.#echo = undefined;
	}
}

export function ignoreEarlierPress(): () => void {
	const watching = new AbortController();
	const listening = { capture: true, signal: watching.signal };
	let echo: ReturnType<typeof setTimeout> | undefined;
	let lifted = false;
	const stop = () => {
		clearTimeout(echo);
		watching.abort();
	};
	const swallow = (event: Event) => {
		event.preventDefault();
		event.stopImmediatePropagation();
	};
	addEventListener("pointerdown", stop, listening);
	addEventListener("pointercancel", stop, listening);
	addEventListener("contextmenu", swallow, listening);
	addEventListener(
		"pointerup",
		() => {
			lifted = true;
			echo ??= setTimeout(stop, CLICK_ECHO_MS);
		},
		listening,
	);
	addEventListener(
		"click",
		(event) => {
			if (!lifted || event.detail === 0) return;
			swallow(event);
			stop();
		},
		listening,
	);
	return stop;
}

function keepTapFromWhatIsBelow({ target, pointerType }: PointerEvent): void {
	if (pointerType === "mouse") return;
	target?.addEventListener("touchend", (event) => event.preventDefault(), {
		once: true,
	});
}

function letGoOfFieldWithoutKeyboard(): void {
	const { activeElement } = document;
	if (softKeyboardVisibility() === false && typesText(activeElement))
		activeElement.blur();
}

export function pressHandlers({
	onPress,
	ignoredPointerId,
}: {
	onPress: () => void;
	ignoredPointerId: () => number | null;
}) {
	const landings = new Map<number, Point>();
	const clicks = new PointerlessClicks();

	return {
		onpointerdown: (event: ElementPointerEvent) => {
			const { pointerId, clientX: x, clientY: y } = event;
			if (!isPrimaryPress(event) || pointerId === ignoredPointerId())
				return;
			landings.set(pointerId, { x, y });
			if (event.pointerType !== "touch")
				event.currentTarget.setPointerCapture(pointerId);
		},
		onpointerup: (event: ElementPointerEvent) => {
			const { pointerId, clientX: x, clientY: y, currentTarget } = event;
			clicks.expectEcho();
			const landing = landings.get(pointerId);
			landings.delete(pointerId);
			if (landing === undefined) return;
			const { left, right, top, bottom } =
				currentTarget.getBoundingClientRect();
			const stayed =
				Math.hypot(x - landing.x, y - landing.y) <= TAP_SLOP_PX;
			const inside = x >= left && x <= right && y >= top && y <= bottom;
			if (!stayed && !inside) return;
			landings.clear();
			keepTapFromWhatIsBelow(event);
			letGoOfFieldWithoutKeyboard();
			onPress();
		},
		onpointercancel: ({ pointerId }: PointerEvent) => {
			landings.delete(pointerId);
		},
		onclick: (event: MouseEvent) => {
			if (clicks.accepts(event)) onPress();
		},
	};
}

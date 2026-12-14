import { focusIsLost } from "#lib/platform/reveal-keyboard-focus.ts";
import {
	consumesScrollKeys,
	keyScrollsToward,
	scrollKeys,
	type ScrollStep,
	scrollTowardEdge,
} from "#lib/util/scroll-keys.ts";
import { hasScrollableOverflowY } from "#lib/util/scroll.ts";

const OVERLAY =
	'[role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"], dialog, [data-sonner-toaster]';

function scrollerAround(element: Element | null): Element | null {
	for (let el = element; el !== null; el = el.parentElement) {
		if (hasScrollableOverflowY(el) && el.scrollHeight > el.clientHeight)
			return el;
	}
	return null;
}

// Browsers scroll what surrounds the focus, or else the document, which never
// scrolls here: each screen scrolls inside itself. The middle of the window
// shows whichever screen, pane or dialog is in front.
export function scrollKeyStart(event: KeyboardEvent): Element | null {
	const { target } = event;
	if (!focusIsLost() && target instanceof Element) {
		const scrollsItself =
			event.key === " " ||
			consumesScrollKeys(target) ||
			target.closest(OVERLAY) !== null ||
			scrollerAround(target) !== null;
		if (scrollsItself) return target;
	}
	return document.elementFromPoint(innerWidth / 2, innerHeight / 2);
}

function stepOf(key: string): ScrollStep {
	switch (key) {
		case "ArrowUp":
		case "ArrowDown":
			return "line";
		case "Home":
		case "End":
			return "end";
		default:
			return "page";
	}
}

export function scrollPageFromKeys(): () => void {
	const onKeyDown = (event: KeyboardEvent) => {
		const { key, altKey, ctrlKey, metaKey } = event;
		if (event.defaultPrevented || altKey || ctrlKey || metaKey) return;
		if (!scrollKeys.has(key)) return;
		const start = scrollKeyStart(event);
		if (start === event.target && !focusIsLost()) return;
		const scroller = scrollerAround(start);
		if (scroller === null) return;
		scrollTowardEdge({
			event,
			edge: keyScrollsToward({ event, edge: "top" }) ? "up" : "down",
			step: stepOf(key),
			scroller,
		});
	};
	window.addEventListener("keydown", onKeyDown);
	return () => window.removeEventListener("keydown", onKeyDown);
}

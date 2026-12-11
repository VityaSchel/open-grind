import { HOVER_POINTER_ROOT_ATTRIBUTE } from "#lib/platform/hover-pointer.ts";
import { focusIsLost } from "#lib/platform/reveal-keyboard-focus.ts";
import { typesText } from "#lib/util/text-entry.ts";

function wouldOpenSoftKeyboard(element: HTMLElement): boolean {
	return (
		typesText(element) &&
		!document.documentElement.hasAttribute(HOVER_POINTER_ROOT_ATTRIBUTE)
	);
}

// A control that disables itself while its work runs drops focus to the page.
export function returnFocusAfterBusy(): () => void {
	const listening = new AbortController();
	const { signal } = listening;
	let focused: HTMLElement | null = null;
	let disabledWhileFocused = false;

	document.addEventListener(
		"focusin",
		({ target }) => {
			focused = target instanceof HTMLElement ? target : null;
			disabledWhileFocused = false;
		},
		{ signal },
	);
	document.addEventListener(
		"focusout",
		() => {
			if (!focused?.matches(":disabled")) focused = null;
		},
		{ signal },
	);

	const observer = new MutationObserver(() => {
		if (focused === null) return;
		if (focused.matches(":disabled")) {
			disabledWhileFocused = true;
			return;
		}
		if (!disabledWhileFocused) return;
		disabledWhileFocused = false;
		if (focusIsLost() && !wouldOpenSoftKeyboard(focused))
			focused.focus({ preventScroll: true });
	});
	observer.observe(document.body, {
		subtree: true,
		attributes: true,
		attributeFilter: ["disabled"],
	});

	return () => {
		listening.abort();
		observer.disconnect();
	};
}

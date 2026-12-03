import type { Attachment } from "svelte/attachments";

import { softKeyboardVisibility } from "#lib/platform/native-insets.ts";

function keepSoftKeyboardUp(event: Event): void {
	if (softKeyboardVisibility() !== false) event.preventDefault();
}

export const holdsFieldFocus: Attachment<HTMLElement> = (node) => {
	node.addEventListener("pointerdown", keepSoftKeyboardUp);
	node.addEventListener("mousedown", keepSoftKeyboardUp);
	return () => {
		node.removeEventListener("pointerdown", keepSoftKeyboardUp);
		node.removeEventListener("mousedown", keepSoftKeyboardUp);
	};
};

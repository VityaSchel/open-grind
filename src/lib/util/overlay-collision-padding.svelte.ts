import { safeArea, type SafeAreaSide } from "#lib/util/safe-area.ts";
import {
	bottomChromeClearance,
	topChromeClearance,
} from "#lib/util/screen-chrome.svelte.ts";

export function overlayCollisionPadding(): Record<SafeAreaSide, number> {
	const insets = safeArea.current;
	return {
		...insets,
		top: Math.max(insets.top, topChromeClearance()),
		bottom: Math.max(insets.bottom, bottomChromeClearance()),
	};
}

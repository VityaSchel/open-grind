const BUTTON_HEIGHT_PX = 32;
const BUTTON_LINE_PX = 20;
const BUTTON_LINE_PAD_PX = 8;
const REST_GAP_PX = 12;
const DEFAULT_TEXT_REM_PX = 16;

function restHeightFor(textRemPx: number): number {
	const button = Math.max(
		BUTTON_HEIGHT_PX,
		(BUTTON_LINE_PX * textRemPx) / DEFAULT_TEXT_REM_PX + BUTTON_LINE_PAD_PX,
	);
	return button + REST_GAP_PX * 2;
}

// The resting Refresh button grows with the system text size, which can change
// while the list is open, and its row grows with it.
export class RestRow {
	height = $state(restHeightFor(DEFAULT_TEXT_REM_PX));

	#textRemPx = $state(DEFAULT_TEXT_REM_PX);

	follow(open: () => boolean): void {
		$effect(() => {
			if (typeof ResizeObserver === "undefined") return;
			const gauge = document.createElement("div");
			gauge.ariaHidden = "true";
			gauge.style.cssText =
				"position: fixed; visibility: hidden; pointer-events: none; width: 0; height: var(--text-rem)";
			document.body.append(gauge);
			const observer = new ResizeObserver(() => {
				this.#textRemPx = gauge.offsetHeight || DEFAULT_TEXT_REM_PX;
			});
			observer.observe(gauge);
			return () => {
				observer.disconnect();
				gauge.remove();
			};
		});
		$effect.pre(() => {
			if (open()) this.height = restHeightFor(this.#textRemPx);
		});
	}
}

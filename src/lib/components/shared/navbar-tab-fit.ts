import type { Attachment } from "svelte/attachments";

const TABS = '[data-slot="navbar-tabs"]';
const ME = '[data-slot="navbar-me"]';
const TAB_LABEL = '[data-slot="navbar-tab-label"]';
const ROOMY_PADDING_GAIN_PX = 8;
const ROUNDING_PX = 0.5;

export function needsCompactTabs({
	compact,
	labelCut,
	freeWidth,
	tabCount,
}: {
	compact: boolean;
	labelCut: boolean;
	freeWidth: number;
	tabCount: number;
}): boolean {
	if (!compact) return labelCut;
	return freeWidth + ROUNDING_PX < tabCount * ROOMY_PADDING_GAIN_PX;
}

function pixels(value: string): number {
	return Number.parseFloat(value) || 0;
}

export function fitNavbarTabs({
	compact,
	setCompact,
}: {
	compact: () => boolean;
	setCompact: (compact: boolean) => void;
}): Attachment<HTMLElement> {
	return (toolbar) => {
		const measure = () => {
			const tabs = toolbar.querySelector<HTMLElement>(TABS);
			const me = toolbar.querySelector<HTMLElement>(ME);
			if (tabs === null || me === null) return;
			const labels = [...tabs.querySelectorAll<HTMLElement>(TAB_LABEL)];
			const style = getComputedStyle(toolbar);
			const freeWidth =
				toolbar.clientWidth -
				pixels(style.paddingInlineStart) -
				pixels(style.paddingInlineEnd) -
				pixels(style.columnGap) -
				tabs.getBoundingClientRect().width -
				me.getBoundingClientRect().width;
			setCompact(
				needsCompactTabs({
					compact: compact(),
					labelCut: labels.some(
						(label) => label.scrollWidth > label.clientWidth,
					),
					freeWidth,
					tabCount: labels.length,
				}),
			);
		};
		const observer = new ResizeObserver(measure);
		observer.observe(toolbar);
		const tabs = toolbar.querySelector<HTMLElement>(TABS);
		if (tabs !== null) {
			observer.observe(tabs);
			for (const label of tabs.querySelectorAll<HTMLElement>(TAB_LABEL))
				if (label.parentElement !== null)
					observer.observe(label.parentElement);
		}
		const fonts = "fonts" in document ? document.fonts : null;
		fonts?.addEventListener("loadingdone", measure);
		return () => {
			observer.disconnect();
			fonts?.removeEventListener("loadingdone", measure);
		};
	};
}

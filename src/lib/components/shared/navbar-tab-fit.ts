import type { Attachment } from "svelte/attachments";

const TABS = '[data-slot="navbar-tabs"]';
const ME = '[data-slot="navbar-me"]';
const TAB_LABEL = '[data-slot="navbar-tab-label"]';
const ROOMY_PADDING_GAIN_PX = 8;
const FULL_ROW_PX = 0.5;
const ROOMY_AGAIN_PX = 1;

export function needsCompactTabs({
	compact,
	freeWidth,
	tabCount,
}: {
	compact: boolean;
	freeWidth: number;
	tabCount: number;
}): boolean {
	if (!compact) return freeWidth < FULL_ROW_PX;
	return freeWidth < tabCount * ROOMY_PADDING_GAIN_PX + ROOMY_AGAIN_PX;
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
		const tabs = toolbar.querySelector<HTMLElement>(TABS);
		const me = toolbar.querySelector<HTMLElement>(ME);
		if (tabs === null || me === null) return;
		const observer = new ResizeObserver(() => {
			const style = getComputedStyle(toolbar);
			setCompact(
				needsCompactTabs({
					compact: compact(),
					freeWidth:
						toolbar.getBoundingClientRect().width -
						pixels(style.paddingInlineStart) -
						pixels(style.paddingInlineEnd) -
						pixels(style.columnGap) -
						tabs.getBoundingClientRect().width -
						me.getBoundingClientRect().width,
					tabCount: tabs.querySelectorAll(TAB_LABEL).length,
				}),
			);
		});
		observer.observe(toolbar);
		observer.observe(tabs);
		return () => observer.disconnect();
	};
}

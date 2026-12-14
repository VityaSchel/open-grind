import type { Attachment } from "svelte/attachments";

const TAB_BORDERS_PX = 2;
const ROOMY_TAB_PX = 24 + TAB_BORDERS_PX;
const TIGHT_TAB_PX = 8 + TAB_BORDERS_PX;
const ENLARGED = 1.05;

export type TabLabelFit = "usual" | "tight" | "currentOnly";

export function fitTabLabels({
	textScale,
	labelWidths,
	room,
}: {
	textScale: number;
	labelWidths: number[];
	room: number;
}): TabLabelFit {
	if (textScale < ENLARGED) return "usual";
	const needed = (tabPx: number) =>
		labelWidths.reduce((sum, width) => sum + width + tabPx, 0);
	if (needed(ROOMY_TAB_PX) <= room) return "usual";
	return needed(TIGHT_TAB_PX) <= room ? "tight" : "currentOnly";
}

function px(length: string): number {
	return Number.parseFloat(length) || 0;
}

// Enlarged text leaves the tabs too narrow for their labels. The gauge is a line
// of the labels' text size, which no tab cuts or hides.
export class TabLabelFitState {
	fit: TabLabelFit = $state("usual");

	readonly #label: string;
	#gaugeLine = 0;
	#gauge: HTMLElement | null = null;

	constructor({ label, linePx }: { label: string; linePx: number }) {
		this.#label = label;
		this.#gaugeLine = linePx;
	}

	gauge: Attachment<HTMLElement> = (node) => {
		this.#gauge = node;
		return () => (this.#gauge = null);
	};

	tabs: Attachment<HTMLElement> = (tabs) => {
		const bar = tabs.parentElement;
		if (bar === null) return;
		const measure = () => this.#measure({ bar, tabs });
		const observer = new ResizeObserver(measure);
		observer.observe(bar);
		if (this.#gauge !== null) observer.observe(this.#gauge);
		return () => observer.disconnect();
	};

	#measure({ bar, tabs }: { bar: HTMLElement; tabs: HTMLElement }): void {
		const others = [...bar.querySelectorAll<HTMLElement>(":scope > *")]
			.filter((child) => child !== tabs)
			.reduce((sum, { offsetWidth }) => sum + offsetWidth, 0);
		const barStyle = getComputedStyle(bar);
		const tabsStyle = getComputedStyle(tabs);
		const spacing =
			px(barStyle.paddingLeft) +
			px(barStyle.paddingRight) +
			px(barStyle.columnGap) +
			px(tabsStyle.paddingLeft) +
			px(tabsStyle.paddingRight);
		this.fit = fitTabLabels({
			textScale: (this.#gauge?.offsetHeight ?? 0) / this.#gaugeLine,
			labelWidths: [
				...tabs.querySelectorAll<HTMLElement>(this.#label),
			].map(({ scrollWidth }) => scrollWidth),
			room: bar.clientWidth - others - spacing,
		});
	}
}

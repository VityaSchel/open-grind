import { liveHistoryIndex } from "#lib/util/history-index.ts";

type ScrollOffsets = { scrollTop: number; photoScrollTop: number };

export type RememberedScroll = { profileId: number } & ScrollOffsets;

const rememberedByEntry = new Map<number, RememberedScroll>();
const AT_START: ScrollOffsets = { scrollTop: 0, photoScrollTop: 0 };

export class ProfileScrollMemory {
	readonly #remembered: Map<number, RememberedScroll>;
	readonly #historyIndex: () => number | undefined;
	#entry: number | undefined;
	#restoring = false;

	constructor({
		remembered = rememberedByEntry,
		historyIndex = liveHistoryIndex,
	}: {
		remembered?: Map<number, RememberedScroll>;
		historyIndex?: () => number | undefined;
	} = {}) {
		this.#remembered = remembered;
		this.#historyIndex = historyIndex;
	}

	enter({ traversal }: { traversal: boolean }): void {
		const entry = this.#historyIndex();
		this.#entry = entry;
		this.#restoring = traversal;
		if (traversal || entry === undefined) return;
		for (const remembered of [...this.#remembered.keys()])
			if (remembered >= entry) this.#remembered.delete(remembered);
	}

	remember({
		profileId,
		...offsets
	}: { profileId: number } & Partial<ScrollOffsets>): void {
		if (this.#entry === undefined) return;
		const remembered = this.#remembered.get(this.#entry);
		const kept =
			remembered?.profileId === profileId ? remembered : AT_START;
		this.#remembered.set(this.#entry, { ...kept, ...offsets, profileId });
	}

	restore({
		profileId,
		scroller,
		photos = null,
	}: {
		profileId: number;
		scroller: HTMLElement | null;
		photos?: HTMLElement | null;
	}): void {
		if (!this.#restoring) return;
		this.#restoring = false;
		const remembered =
			this.#entry === undefined
				? undefined
				: this.#remembered.get(this.#entry);
		if (remembered?.profileId !== profileId) return;
		if (scroller) scroller.scrollTop = remembered.scrollTop;
		if (photos) photos.scrollTop = remembered.photoScrollTop;
	}
}

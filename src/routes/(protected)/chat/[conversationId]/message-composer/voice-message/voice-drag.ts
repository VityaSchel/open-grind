export const LOCK_DRAG_PX = 60;
export const CANCEL_DRAG_PX = 200;
export const AXIS_SLOP_PX = 20;
export const AXIS_RETURN_PX = 10;
export const LEAST_TRAVEL_PX = 60;
export const CANCEL_TRAVEL_PX = CANCEL_DRAG_PX - AXIS_SLOP_PX;
export const LOCK_TRAVEL_PX = LOCK_DRAG_PX - AXIS_SLOP_PX;

type Point = { x: number; y: number };

type Travel = { aside: number; up: number };

function spanFrom({ origin, distance }: { origin: number; distance: number }) {
	const from = origin + AXIS_SLOP_PX;
	const least = Math.min(LEAST_TRAVEL_PX, distance - AXIS_SLOP_PX);
	return { from, to: Math.max(distance, from + least) };
}

export class VoiceDrag {
	readonly #landing: Point;
	readonly #towardStart: 1 | -1;
	#axis: "undecided" | "lock" | "cancel" = "undecided";
	#origin: Travel = { aside: 0, up: 0 };
	#finger: Travel = { aside: 0, up: 0 };

	constructor({
		landing,
		towardStart,
	}: {
		landing: Point;
		towardStart: 1 | -1;
	}) {
		this.#landing = landing;
		this.#towardStart = towardStart;
	}

	get sliding(): boolean {
		return this.#axis === "cancel";
	}

	get dragPx(): number {
		if (this.#axis !== "cancel") return 0;
		const { from } = this.#slide;
		return Math.min(
			Math.max(this.#finger.aside - from, 0),
			CANCEL_TRAVEL_PX,
		);
	}

	get risePx(): number {
		return Math.min(Math.max(this.#finger.up, 0), this.#rise.to);
	}

	get lockProgress(): number {
		if (this.#axis !== "lock") return 0;
		const { from, to } = this.#rise;
		return Math.min(Math.max(this.#finger.up - from, 0) / (to - from), 1);
	}

	get reached(): "lock" | "cancel" | null {
		switch (this.#axis) {
			case "undecided":
				return null;
			case "lock":
				return this.#finger.up >= this.#rise.to ? "lock" : null;
			case "cancel":
				return this.#finger.aside >= this.#slide.to ? "cancel" : null;
		}
	}

	moveTo({ x, y }: Point): void {
		const before = this.#finger;
		this.#finger = {
			aside: (x - this.#landing.x) * this.#towardStart,
			up: this.#landing.y - y,
		};
		this.#giveUpAxis(before);
		if (this.#axis !== "undecided") return;
		this.#followBack();
		this.#chooseAxis();
	}

	get #slide() {
		return spanFrom({
			origin: this.#origin.aside,
			distance: CANCEL_DRAG_PX,
		});
	}

	get #rise() {
		return spanFrom({ origin: this.#origin.up, distance: LOCK_DRAG_PX });
	}

	#giveUpAxis(before: Travel): void {
		const { aside, up } = this.#finger;
		switch (this.#axis) {
			case "undecided":
				return;
			case "lock": {
				const floor = this.#origin.up + AXIS_RETURN_PX;
				if (up > Math.max(AXIS_SLOP_PX, floor)) return;
				this.#origin = { aside: before.aside, up };
				break;
			}
			case "cancel":
				if (aside > this.#origin.aside + AXIS_RETURN_PX) return;
				this.#origin = { aside, up: before.up };
				break;
		}
		this.#axis = "undecided";
	}

	#followBack(): void {
		const { aside, up } = this.#finger;
		this.#origin = {
			aside: Math.max(Math.min(this.#origin.aside, aside), 0),
			up: Math.max(Math.min(this.#origin.up, up), 0),
		};
	}

	#chooseAxis(): void {
		const aside = this.#finger.aside - this.#origin.aside;
		const up = this.#finger.up - this.#origin.up;
		const sideways = Math.abs(aside) > up;
		if ((sideways ? aside : up) <= AXIS_SLOP_PX) return;
		this.#axis = sideways ? "cancel" : "lock";
	}
}

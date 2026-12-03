export const UNITS_PER_RADIUS = 1000;
const LONGEST_STEP_MS = 100;
export const GROW_MS = 400;
export const LEAVE_MS = 100;
const SHRINK_FROM_DRAG = 0.3;
const LOUD_GROWTH = 0.8;
const SILENT_SPEED = 0.8;
const LOUD_SPEED = 8.2;
const ANGLE_SPREAD = 0.05;
const LEG_PACE = { least: 1.02, most: 1.2 };

export const OUTER_RIPPLE = {
	pointCount: 12,
	opacity: 0.3,
	distance: { least: 1.22, most: 1.395 },
	silentScale: 0.878,
	riseMs: 205,
	fallMs: 275,
};

export const INNER_RIPPLE = {
	pointCount: 11,
	opacity: 0.15,
	distance: { least: 1.15, most: 1.37 },
	silentScale: 0.926,
	riseMs: 320,
	fallMs: 375,
};

const FULL_TURN = 2 * Math.PI;

type Range = { least: number; most: number };

type Random = () => number;

type RippleStyle = typeof OUTER_RIPPLE;

export type Spot = { angle: number; distance: number };

export type Ripple = { readonly path: string; readonly scale: number };

function clamp({ value, least, most }: { value: number } & Range) {
	return Math.min(Math.max(value, least), most);
}

function clampToUnit(value: number) {
	return clamp({ value, least: 0, most: 1 });
}

function pickFrom({ range, random }: { range: Range; random: Random }) {
	return range.least + (range.most - range.least) * random();
}

function slopeThrough({ before, after }: { before: number; after: number }) {
	if (before * after <= 0) return 0;
	return (2 * before * after) / (before + after);
}

function position({ x, y }: { x: number; y: number }) {
	return `${Math.round(x * UNITS_PER_RADIUS)} ${Math.round(y * UNITS_PER_RADIUS)}`;
}

export function outlineThrough(spots: readonly Spot[]): string {
	const sides = spots.map((spot, index) => {
		const next = spots[(index + 1) % spots.length]!;
		const turn = (next.angle - spot.angle + FULL_TURN) % FULL_TURN;
		return {
			handle: (4 / 3) * Math.tan(turn / 4),
			slope: (next.distance - spot.distance) / turn,
		};
	});
	const knots = spots.map(({ angle, distance }, index) => {
		const slope = slopeThrough({
			before: sides.at(index - 1)!.slope,
			after: sides[index]!.slope,
		});
		const cos = Math.cos(angle);
		const sin = Math.sin(angle);
		return {
			x: distance * cos,
			y: distance * sin,
			alongX: slope * cos - distance * sin,
			alongY: slope * sin + distance * cos,
		};
	});
	const curves = knots.map((knot, index) => {
		const next = knots[(index + 1) % knots.length]!;
		const { handle } = sides[index]!;
		const leaving = position({
			x: knot.x + knot.alongX * handle,
			y: knot.y + knot.alongY * handle,
		});
		const arriving = position({
			x: next.x - next.alongX * handle,
			y: next.y - next.alongY * handle,
		});
		return ["C", leaving, " ", arriving, " ", position(next)];
	});
	return ["M", position(knots[0]!), ...curves.flat(), "Z"].join("");
}

export function rippleStepMs(elapsedMs: number): number {
	return clamp({ value: elapsedMs, least: 0, most: LONGEST_STEP_MS });
}

export function ripplePresence({
	shownMs,
	leavingMs,
	drag,
}: {
	shownMs: number;
	leavingMs: number;
	drag: number;
}): number {
	const ungrown = 1 - clampToUnit(shownMs / GROW_MS);
	const unslid = clampToUnit((1 - drag) / (1 - SHRINK_FROM_DRAG));
	const remaining = 1 - clampToUnit(leavingMs / LEAVE_MS);
	return (1 - ungrown ** 3) * unslid * remaining;
}

class SmoothLoudness {
	readonly #riseMs: number;
	readonly #fallMs: number;
	#level = 0;
	#target = 0;
	#perMs = 0;

	constructor({ riseMs, fallMs }: { riseMs: number; fallMs: number }) {
		this.#riseMs = riseMs;
		this.#fallMs = fallMs;
	}

	get level(): number {
		return this.#level;
	}

	aimAt(target: number): void {
		if (target === this.#target) return;
		const ms = target > this.#level ? this.#riseMs : this.#fallMs;
		this.#target = target;
		this.#perMs = (target - this.#level) / ms;
	}

	advanceAndSum(stepMs: number): number {
		const before = this.#level;
		const arrivalMs =
			this.#perMs === 0 ? 0 : (this.#target - before) / this.#perMs;
		const movingMs = Math.min(stepMs, arrivalMs);
		this.#level =
			stepMs < arrivalMs ? before + this.#perMs * stepMs : this.#target;
		return (
			((before + this.#level) / 2) * movingMs +
			this.#target * (stepMs - movingMs)
		);
	}
}

class WanderingPoint {
	readonly #nextSpot: () => Spot;
	readonly #nextPace: () => number;
	#from: Spot;
	#to: Spot;
	#pace: number;
	#covered = 0;

	constructor({
		nextSpot,
		nextPace,
	}: {
		nextSpot: () => Spot;
		nextPace: () => number;
	}) {
		this.#nextSpot = nextSpot;
		this.#nextPace = nextPace;
		this.#from = nextSpot();
		this.#to = nextSpot();
		this.#pace = nextPace();
	}

	get spot(): Spot {
		const along = (key: keyof Spot) =>
			this.#from[key] + (this.#to[key] - this.#from[key]) * this.#covered;
		return { angle: along("angle"), distance: along("distance") };
	}

	wander(effort: number): void {
		let left = effort;
		while (left >= this.#effortToArrive) {
			left -= this.#effortToArrive;
			this.#from = this.#to;
			this.#to = this.#nextSpot();
			this.#pace = this.#nextPace();
			this.#covered = 0;
		}
		this.#covered += left * this.#pace;
	}

	get #effortToArrive(): number {
		return (1 - this.#covered) / this.#pace;
	}
}

class WanderingRipple implements Ripple {
	readonly #silentScale: number;
	readonly #loudness: SmoothLoudness;
	readonly #points: WanderingPoint[];

	constructor({ style, random }: { style: RippleStyle; random: Random }) {
		const sector = FULL_TURN / style.pointCount;
		const offset = {
			least: -ANGLE_SPREAD * sector,
			most: ANGLE_SPREAD * sector,
		};
		this.#silentScale = style.silentScale;
		this.#loudness = new SmoothLoudness(style);
		this.#points = Array.from(
			{ length: style.pointCount },
			(_, index) =>
				new WanderingPoint({
					nextSpot: () => ({
						angle:
							index * sector +
							pickFrom({ range: offset, random }),
						distance: pickFrom({ range: style.distance, random }),
					}),
					nextPace: () => pickFrom({ range: LEG_PACE, random }),
				}),
		);
	}

	get path(): string {
		return outlineThrough(this.#points.map((point) => point.spot));
	}

	get scale(): number {
		return this.#silentScale + LOUD_GROWTH * this.#loudness.level;
	}

	advance({ stepMs, loudness }: { stepMs: number; loudness: number }): void {
		this.#loudness.aimAt(loudness);
		const loudMs = this.#loudness.advanceAndSum(stepMs);
		const effort = (SILENT_SPEED * stepMs + LOUD_SPEED * loudMs) / 1000;
		for (const point of this.#points) point.wander(effort);
	}
}

export class VoiceRipples {
	readonly #outer: WanderingRipple;
	readonly #inner: WanderingRipple;

	constructor({ random }: { random: Random }) {
		this.#outer = new WanderingRipple({ style: OUTER_RIPPLE, random });
		this.#inner = new WanderingRipple({ style: INNER_RIPPLE, random });
	}

	get outer(): Ripple {
		return this.#outer;
	}

	get inner(): Ripple {
		return this.#inner;
	}

	advance({
		elapsedMs,
		loudness,
	}: {
		elapsedMs: number;
		loudness: number;
	}): void {
		const step = {
			stepMs: rippleStepMs(elapsedMs),
			loudness: clampToUnit(loudness),
		};
		this.#outer.advance(step);
		this.#inner.advance(step);
	}
}

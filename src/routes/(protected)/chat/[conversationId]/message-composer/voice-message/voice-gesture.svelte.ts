import { holdTouch } from "#lib/platform/held-touch.ts";
import {
	type ElementPointerEvent,
	isPrimaryPress,
	PointerlessClicks,
	TAP_SLOP_PX,
} from "./press.ts";
import { VoiceDrag } from "./voice-drag.ts";

export const HOLD_MS = 200;
export const LIFT_PATIENCE_MS = 250;
const PRIMARY_BUTTON = 1;

type Press = {
	pointerId: number;
	pointerType: string;
	landing: { x: number; y: number };
	at: { x: number; y: number };
	landedAt: number;
	drag: VoiceDrag;
	holding: boolean;
};

function travelled({ landing, at }: Press): number {
	return Math.hypot(at.x - landing.x, at.y - landing.y);
}

function mouseIsUp({ pointerType, buttons }: PointerEvent): boolean {
	return pointerType === "mouse" && (buttons & PRIMARY_BUTTON) === 0;
}

export class VoiceGesture {
	readonly #onTap: () => void;
	readonly #onHold: () => void;
	readonly #onRelease: () => void;
	readonly #onLock: () => void;
	readonly #onCancel: () => void;
	readonly #onInterrupted: () => void;
	readonly #enabled: () => boolean;
	readonly #direction: () => "ltr" | "rtl";
	readonly #clicks = new PointerlessClicks();

	#dragPx = $state(0);
	#risePx = $state(0);
	#lockProgress = $state(0);
	#sliding = $state(false);
	#ignored = $state.raw<Pick<Press, "pointerId" | "pointerType"> | null>(
		null,
	);
	#press: Press | null = null;
	#holdTimer: ReturnType<typeof setTimeout> | undefined;
	#liftTimer: ReturnType<typeof setTimeout> | undefined;
	#releaseTouch: (() => void) | undefined;
	#watch: AbortController | null = null;

	constructor({
		onTap,
		onHold,
		onRelease,
		onLock,
		onCancel,
		onInterrupted,
		enabled,
		direction,
	}: {
		onTap: () => void;
		onHold: () => void;
		onRelease: () => void;
		onLock: () => void;
		onCancel: () => void;
		onInterrupted: () => void;
		enabled: () => boolean;
		direction: () => "ltr" | "rtl";
	}) {
		this.#onTap = onTap;
		this.#onHold = onHold;
		this.#onRelease = onRelease;
		this.#onLock = onLock;
		this.#onCancel = onCancel;
		this.#onInterrupted = onInterrupted;
		this.#enabled = enabled;
		this.#direction = direction;
	}

	readonly handlers = {
		onpointerdown: (event: ElementPointerEvent) => this.#onDown(event),
		onpointerup: (event: PointerEvent) => this.#onUp(event),
		onpointercancel: (event: PointerEvent) =>
			this.#onTakenAway({ event, lifted: true }),
		onlostpointercapture: (event: PointerEvent) =>
			this.#onTakenAway({ event, lifted: false }),
		onclick: (event: MouseEvent) => this.#onClick(event),
	};

	get dragPx(): number {
		return this.#dragPx;
	}

	get risePx(): number {
		return this.#risePx;
	}

	get lockProgress(): number {
		return this.#lockProgress;
	}

	get sliding(): boolean {
		return this.#sliding;
	}

	get pressing(): boolean {
		return this.#press !== null || this.#ignored !== null;
	}

	get ignoredPointerId(): number | null {
		return this.#ignored?.pointerId ?? null;
	}

	reset(): void {
		this.#drop({ lifted: false });
		this.#settle();
	}

	destroy(): void {
		this.#drop({ lifted: true });
		this.#ignored = null;
		this.#unwatchWhenIdle();
		this.#clicks.destroy();
		this.#settle();
	}

	#onDown(event: ElementPointerEvent): void {
		if (!isPrimaryPress(event) || this.#press !== null || !this.#enabled())
			return;
		const { pointerId, pointerType, clientX, clientY, timeStamp } = event;
		const press: Press = {
			pointerId,
			pointerType,
			landing: { x: clientX, y: clientY },
			at: { x: clientX, y: clientY },
			landedAt: timeStamp,
			drag: new VoiceDrag({
				landing: { x: clientX, y: clientY },
				towardStart: this.#direction() === "rtl" ? 1 : -1,
			}),
			holding: false,
		};
		this.#press = press;
		this.#settle();
		this.#releaseTouch = holdTouch();
		this.#watchWindow();
		this.#holdTimer = setTimeout(() => this.#hold(press), HOLD_MS);
		if (pointerType === "mouse")
			event.currentTarget.setPointerCapture(pointerId);
	}

	#hold(press: Press): void {
		if (!this.#enabled()) {
			this.#drop({ lifted: false });
			return;
		}
		press.holding = true;
		this.#onHold();
		if (this.#press === press) this.#follow(press);
	}

	#onMove(event: PointerEvent): void {
		const press = this.#press;
		if (press === null || press.pointerId !== event.pointerId) return;
		press.at = { x: event.clientX, y: event.clientY };
		if (press.holding) this.#follow(press);
	}

	#follow({ drag, at }: Press): void {
		drag.moveTo(at);
		this.#dragPx = drag.dragPx;
		this.#risePx = drag.risePx;
		this.#lockProgress = drag.lockProgress;
		this.#sliding = drag.sliding;
		switch (drag.reached) {
			case null:
				return;
			case "lock":
				this.#drop({ lifted: false });
				this.#onLock();
				return;
			case "cancel":
				this.#drop({ lifted: false });
				this.#onCancel();
				this.#settle();
				return;
		}
	}

	#onUp(event: PointerEvent): void {
		this.#clicks.expectEcho();
		const press = this.#press;
		if (press?.pointerId === event.pointerId) {
			this.#onMove(event);
			if (this.#press === press) {
				this.#drop({ lifted: true });
				this.#lift({ press, at: event.timeStamp });
			}
		}
		this.#forgetIgnored(event.pointerId);
	}

	#lift({ press, at }: { press: Press; at: number }): void {
		const tapped =
			at - press.landedAt < HOLD_MS && travelled(press) <= TAP_SLOP_PX;
		if (!press.holding) {
			if (tapped && this.#enabled()) this.#onTap();
			return;
		}
		if (tapped) this.#onLock();
		else this.#onRelease();
		this.#settle();
	}

	#onTakenAway({
		event,
		lifted,
	}: {
		event: PointerEvent;
		lifted: boolean;
	}): void {
		if (this.#press?.pointerId === event.pointerId)
			this.#interrupt({ press: this.#press, lifted });
		if (lifted) this.#forgetIgnored(event.pointerId);
	}

	#interrupt({ press, lifted }: { press: Press; lifted: boolean }): void {
		this.#drop({ lifted });
		if (!press.holding) return;
		this.#onInterrupted();
		this.#settle();
	}

	#onClick(event: MouseEvent): void {
		if (this.#press !== null || !this.#clicks.accepts(event)) return;
		if (this.#enabled()) this.#onTap();
	}

	#drop({ lifted }: { lifted: boolean }): void {
		const press = this.#press;
		if (press === null) return;
		this.#press = null;
		clearTimeout(this.#holdTimer);
		this.#releaseTouch?.();
		this.#releaseTouch = undefined;
		if (!lifted) this.#ignored = press;
	}

	#settle(): void {
		this.#dragPx = 0;
		this.#risePx = 0;
		this.#lockProgress = 0;
		this.#sliding = false;
	}

	#forgetIgnored(pointerId: number): void {
		if (this.#ignored?.pointerId === pointerId) this.#ignored = null;
		this.#unwatchWhenIdle();
	}

	#watchWindow(): void {
		if (this.#watch !== null) return;
		this.#watch = new AbortController();
		const listening = { capture: true, signal: this.#watch.signal };
		addEventListener(
			"pointermove",
			(event) => this.#onWindowMove(event),
			listening,
		);
		addEventListener("pointerup", this.handlers.onpointerup, listening);
		addEventListener(
			"pointercancel",
			this.handlers.onpointercancel,
			listening,
		);
		addEventListener(
			"pointerdown",
			(event) => this.#onMissedLift(event),
			listening,
		);
	}

	#onWindowMove(event: PointerEvent): void {
		if (!mouseIsUp(event)) this.#onMove(event);
		else if (event.button === 0) this.#onUp(event);
		else this.#awaitLift(event);
	}

	#awaitLift(event: PointerEvent): void {
		this.#liftTimer ??= setTimeout(
			() => this.#onMissedLift(event),
			LIFT_PATIENCE_MS,
		);
	}

	#onMissedLift({ isPrimary, pointerType }: PointerEvent): void {
		if (!isPrimary) return;
		if (this.#press?.pointerType === pointerType)
			this.#interrupt({ press: this.#press, lifted: true });
		if (this.#ignored?.pointerType === pointerType) this.#ignored = null;
		this.#unwatchWhenIdle();
	}

	#unwatchWhenIdle(): void {
		clearTimeout(this.#liftTimer);
		this.#liftTimer = undefined;
		if (this.#press !== null || this.#ignored !== null) return;
		this.#watch?.abort();
		this.#watch = null;
	}
}

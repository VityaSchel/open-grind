// @vitest-environment jsdom

import {
	afterEach,
	beforeEach,
	describe,
	expect,
	it,
	onTestFinished,
	vi,
} from "vitest";

import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import {
	CLICK_ECHO_MS,
	ignoreEarlierPress,
	pressHandlers,
	TAP_SLOP_PX,
} from "./press";

const BUTTON = { left: 100, top: 100, right: 166, bottom: 166 };
const CENTER = { x: 133, y: 133 };

let button: HTMLElement;

function setup({ ignored = null }: { ignored?: number | null } = {}) {
	const onPress = vi.fn();
	const state = { ignored };
	const capture = vi.fn();
	button.setPointerCapture = capture;
	const handlers = pressHandlers({
		onPress,
		ignoredPointerId: () => state.ignored,
	});
	for (const [name, handler] of Object.entries(handlers))
		button.addEventListener(name.slice(2), handler as EventListener);
	return { onPress, state, capture };
}

function pointer(
	type: string,
	{
		pointerId = 1,
		pointerType = "touch",
		pressedButton = 0,
		ctrlKey = false,
		x = CENTER.x,
		y = CENTER.y,
	}: {
		pointerId?: number;
		pointerType?: string;
		pressedButton?: number;
		ctrlKey?: boolean;
		x?: number;
		y?: number;
	} = {},
): void {
	const event = new MouseEvent(type, {
		bubbles: true,
		button: pressedButton,
		ctrlKey,
		clientX: x,
		clientY: y,
	});
	Object.assign(event, { pointerId, pointerType });
	button.dispatchEvent(event);
}

function click({
	detail,
	pointerType,
}: {
	detail: number;
	pointerType?: string;
}): void {
	const event = new MouseEvent("click", { bubbles: true, detail });
	if (pointerType !== undefined) Object.assign(event, { pointerType });
	button.dispatchEvent(event);
}

beforeEach(() => {
	vi.useFakeTimers();
	runningOn("windows");
	button = document.createElement("button");
	button.getBoundingClientRect = () => ({
		...BUTTON,
		x: BUTTON.left,
		y: BUTTON.top,
		width: BUTTON.right - BUTTON.left,
		height: BUTTON.bottom - BUTTON.top,
		toJSON: () => BUTTON,
	});
	document.body.append(button);
});

afterEach(() => {
	button.remove();
	resetPlatform();
	delete window.__AndroidInsets;
	delete window.__iosInsets;
	vi.useRealTimers();
});

describe("pressHandlers", () => {
	it("presses on the lift, not on the touch", () => {
		const { onPress } = setup();

		pointer("pointerdown");
		expect(onPress).not.toHaveBeenCalled();
		pointer("pointerup");

		expect(onPress).toHaveBeenCalledOnce();
	});

	it("presses for a second finger, which browsers never click for", () => {
		const { onPress } = setup({ ignored: 1 });

		pointer("pointerdown", { pointerId: 2 });
		pointer("pointerup", { pointerId: 2 });

		expect(onPress).toHaveBeenCalledOnce();
	});

	it("ignores the finger that already did its job", () => {
		const { onPress } = setup({ ignored: 1 });

		pointer("pointerdown");
		pointer("pointerup");

		expect(onPress).not.toHaveBeenCalled();
	});

	it("reads which finger is ignored at the time of the press", () => {
		const { onPress, state } = setup({ ignored: 1 });

		state.ignored = null;
		pointer("pointerdown");
		pointer("pointerup");

		expect(onPress).toHaveBeenCalledOnce();
	});

	it("ignores the lift of a finger that landed somewhere else", () => {
		const { onPress } = setup();

		pointer("pointerup");

		expect(onPress).not.toHaveBeenCalled();
	});

	it.each([0, 1])("does not press again for its click of detail %i", (d) => {
		const { onPress } = setup();

		pointer("pointerdown");
		pointer("pointerup");
		click({ detail: d });

		expect(onPress).toHaveBeenCalledOnce();
	});

	it("presses once when two fingers press it together", () => {
		const { onPress } = setup();

		pointer("pointerdown");
		pointer("pointerdown", { pointerId: 2 });
		pointer("pointerup", { pointerId: 2 });
		pointer("pointerup");

		expect(onPress).toHaveBeenCalledOnce();
	});

	it("presses each time it is pressed", () => {
		const { onPress } = setup();

		pointer("pointerdown");
		pointer("pointerup");
		pointer("pointerdown");
		pointer("pointerup");

		expect(onPress).toHaveBeenCalledTimes(2);
	});

	it("does not press when the finger slides off before lifting", () => {
		const { onPress } = setup();

		pointer("pointerdown");
		pointer("pointerup", { x: BUTTON.left - 1 });

		expect(onPress).not.toHaveBeenCalled();
	});

	it.each([
		{ x: BUTTON.right, y: BUTTON.bottom },
		{ x: BUTTON.left, y: BUTTON.top },
	])("presses when the finger slides to $x,$y and stays on it", (lift) => {
		const { onPress } = setup();

		pointer("pointerdown");
		pointer("pointerup", lift);

		expect(onPress).toHaveBeenCalledOnce();
	});

	it("forgets a finger that lifted somewhere else", () => {
		const { onPress } = setup();

		pointer("pointerdown");
		pointer("pointerup", { x: BUTTON.left - 1 });
		pointer("pointerup");

		expect(onPress).not.toHaveBeenCalled();
	});

	it("forgives a finger that rolls a little over the edge", () => {
		const { onPress } = setup();

		pointer("pointerdown", { x: BUTTON.left });
		pointer("pointerup", { x: BUTTON.left - TAP_SLOP_PX });
		expect(onPress).toHaveBeenCalledOnce();
		pointer("pointerdown", { x: BUTTON.left });
		pointer("pointerup", { x: BUTTON.left - TAP_SLOP_PX - 1 });

		expect(onPress).toHaveBeenCalledOnce();
	});

	it("does not press when the touch is taken away", () => {
		const { onPress } = setup();

		pointer("pointerdown");
		pointer("pointercancel");
		pointer("pointerup");

		expect(onPress).not.toHaveBeenCalled();
	});

	it("presses for the left mouse button and captures it", () => {
		const { onPress, capture } = setup();

		pointer("pointerdown", { pointerType: "mouse" });
		pointer("pointerup", { pointerType: "mouse" });
		click({ detail: 1, pointerType: "mouse" });

		expect(onPress).toHaveBeenCalledOnce();
		expect(capture).toHaveBeenCalledExactlyOnceWith(1);
	});

	it("captures a pen, whose lift would otherwise be missed beside it", () => {
		const { capture } = setup();

		pointer("pointerdown", { pointerType: "pen", pointerId: 3 });

		expect(capture).toHaveBeenCalledExactlyOnceWith(3);
	});

	it("never captures a touch", () => {
		const { capture } = setup();

		pointer("pointerdown");
		pointer("pointerup");

		expect(capture).not.toHaveBeenCalled();
	});

	it.each([
		{ platform: "macos", presses: 0 },
		{ platform: "linux", presses: 1 },
		{ platform: "windows", presses: 1 },
	] as const)(
		"presses $presses times for a Control-click on $platform",
		({ platform, presses }) => {
			runningOn(platform);
			const { onPress } = setup();

			pointer("pointerdown", { pointerType: "mouse", ctrlKey: true });
			pointer("pointerup", { pointerType: "mouse", ctrlKey: true });
			click({ detail: 1, pointerType: "mouse" });

			expect(onPress).toHaveBeenCalledTimes(presses);
		},
	);

	it("does not press for another mouse button", () => {
		const { onPress } = setup();

		pointer("pointerdown", { pointerType: "mouse", pressedButton: 2 });
		pointer("pointerup", { pointerType: "mouse", pressedButton: 2 });

		expect(onPress).not.toHaveBeenCalled();
	});

	it("does not press for the click of a mouse that was dragged off", () => {
		const { onPress } = setup();

		pointer("pointerdown", { pointerType: "mouse" });
		pointer("pointerup", { pointerType: "mouse", x: 0, y: 0 });
		click({ detail: 0 });

		expect(onPress).not.toHaveBeenCalled();
	});

	it.each([{ detail: 0 }, { detail: 1, pointerType: "" }])(
		"presses for a keyboard or assistive click %o",
		(event) => {
			const { onPress } = setup();

			click(event);

			expect(onPress).toHaveBeenCalledOnce();
		},
	);

	it.each([
		{ detail: 1 },
		{ detail: 1, pointerType: "touch" },
		{ detail: 1, pointerType: "mouse" },
	])("ignores the click %o of a press that began elsewhere", (event) => {
		const { onPress } = setup();

		click(event);

		expect(onPress).not.toHaveBeenCalled();
	});

	it("waits out the trailing click of the latest press", () => {
		const { onPress } = setup();

		pointer("pointerdown");
		pointer("pointerup");
		vi.advanceTimersByTime(CLICK_ECHO_MS - 1);
		pointer("pointerdown");
		pointer("pointerup");
		vi.advanceTimersByTime(CLICK_ECHO_MS - 1);
		click({ detail: 0 });

		expect(onPress).toHaveBeenCalledTimes(2);
	});

	it("accepts the keyboard again once the trailing click cannot come", () => {
		const { onPress } = setup();

		pointer("pointerdown", { pointerId: 2 });
		pointer("pointerup", { pointerId: 2 });
		vi.advanceTimersByTime(CLICK_ECHO_MS - 1);
		click({ detail: 0 });
		expect(onPress).toHaveBeenCalledOnce();
		vi.advanceTimersByTime(1);
		click({ detail: 0 });

		expect(onPress).toHaveBeenCalledTimes(2);
	});
});

describe("a tap that pressed", () => {
	function liftTouchFrom(target: EventTarget): boolean {
		const lift = new Event("touchend", { bubbles: true, cancelable: true });
		target.dispatchEvent(lift);
		return lift.defaultPrevented;
	}

	it.each(["touch", "pen"])(
		"by %s clicks nothing that the press uncovered",
		(pointerType) => {
			setup();

			pointer("pointerdown", { pointerType });
			pointer("pointerup", { pointerType });

			expect(liftTouchFrom(button)).toBe(true);
		},
	);

	it("clicks nothing even when the press took the button away", () => {
		const { onPress } = setup();
		onPress.mockImplementation(() => button.remove());

		pointer("pointerdown");
		pointer("pointerup");

		expect(liftTouchFrom(button)).toBe(true);
	});

	it("leaves the next touch alone", () => {
		setup();

		pointer("pointerdown");
		pointer("pointerup");
		liftTouchFrom(button);

		expect(liftTouchFrom(button)).toBe(false);
	});

	it.each([
		["a mouse pressed it", { pointerType: "mouse" }],
		["it slid off", { x: BUTTON.left - 1 }],
	])("has no touch to hold back when %s", (_what, lift) => {
		setup();

		pointer("pointerdown", lift);
		pointer("pointerup", { ...lift, y: BUTTON.bottom });

		expect(liftTouchFrom(button)).toBe(false);
	});
});

describe("the focus of a press", () => {
	const keyboards = {
		android: (shown: boolean) => {
			window.__AndroidInsets = {
				top: () => 0,
				bottom: () => 0,
				left: () => 0,
				right: () => 0,
				imeVisible: () => shown,
			};
		},
		ios: (shown: boolean) => {
			window.__iosInsets = {
				top: 0,
				bottom: 0,
				left: 0,
				right: 0,
				ime: shown,
			};
		},
	};

	function focus(tag: "textarea" | "input" | "button"): HTMLElement {
		const element = document.createElement(tag);
		document.body.append(element);
		onTestFinished(() => element.remove());
		element.focus();
		return element;
	}

	function press() {
		const { onPress } = setup();
		let focusedByThen: Element | null = null;
		onPress.mockImplementation(() => {
			focusedByThen = document.activeElement;
		});
		pointer("pointerdown");
		pointer("pointerup");
		return focusedByThen;
	}

	describe.each(["android", "ios"] as const)("on %s", (os) => {
		beforeEach(() => {
			runningOn(os);
		});

		it.each(["textarea", "input"] as const)(
			"leaves a %s whose keyboard is down before it acts",
			(tag) => {
				keyboards[os](false);
				focus(tag);

				expect(press()).toBe(document.body);
			},
		);

		it("stays in a field whose keyboard is up", () => {
			keyboards[os](true);
			const field = focus("textarea");

			expect(press()).toBe(field);
		});

		it("stays on a button, which raises no keyboard", () => {
			keyboards[os](false);
			const other = focus("button");

			expect(press()).toBe(other);
		});
	});

	it.each(["linux", "macos", "windows"] as const)(
		"stays in a field on %s, which knows no soft keyboard",
		(os) => {
			runningOn(os);
			const field = focus("textarea");

			expect(press()).toBe(field);
		},
	);
});

describe("ignoreEarlierPress", () => {
	let stop = () => {};

	beforeEach(() => {
		vi.useFakeTimers();
	});

	afterEach(() => {
		stop();
		vi.useRealTimers();
	});

	function windowPointer(type: string, pointerId = 1) {
		const event = new MouseEvent(type, { bubbles: true });
		Object.assign(event, { pointerId, pointerType: "touch" });
		button.dispatchEvent(event);
	}

	function reaches(type: string, { detail = 1 } = {}): boolean {
		const heard = vi.fn();
		button.addEventListener(type, heard, { once: true });
		const event = new MouseEvent(type, {
			bubbles: true,
			cancelable: true,
			detail,
		});
		button.dispatchEvent(event);
		button.removeEventListener(type, heard);
		expect(event.defaultPrevented).toBe(heard.mock.calls.length === 0);
		return heard.mock.calls.length === 1;
	}

	it("swallows the one click that follows the lift of the earlier press", () => {
		stop = ignoreEarlierPress();

		windowPointer("pointerup");

		expect(reaches("click")).toBe(false);
		expect(reaches("click")).toBe(true);
	});

	it("swallows the menu of the earlier press while it is held and as it lifts", () => {
		stop = ignoreEarlierPress();

		expect(reaches("contextmenu")).toBe(false);
		windowPointer("pointerup");
		expect(reaches("contextmenu")).toBe(false);
		vi.advanceTimersByTime(CLICK_ECHO_MS);

		expect(reaches("contextmenu")).toBe(true);
	});

	it("swallows only a click that comes soon after the lift", () => {
		stop = ignoreEarlierPress();

		windowPointer("pointerup");
		vi.advanceTimersByTime(CLICK_ECHO_MS);

		expect(reaches("click")).toBe(true);
	});

	it("swallows nothing once a new press begins", () => {
		stop = ignoreEarlierPress();

		windowPointer("pointerup");
		windowPointer("pointerdown", 2);

		expect(reaches("click")).toBe(true);
		expect(reaches("contextmenu")).toBe(true);
	});

	it("swallows nothing for a press the system took away", () => {
		stop = ignoreEarlierPress();

		windowPointer("pointercancel");

		expect(reaches("contextmenu")).toBe(true);
		windowPointer("pointerup");
		expect(reaches("click")).toBe(true);
	});

	it("lets a click from the keyboard or assistive technology through", () => {
		stop = ignoreEarlierPress();
		windowPointer("pointerup");

		expect(reaches("click", { detail: 0 })).toBe(true);
		expect(reaches("click")).toBe(false);
	});

	it("lets a click that no lift came before through", () => {
		stop = ignoreEarlierPress();

		expect(reaches("click")).toBe(true);
	});

	it("waits for the echo of the first lift only", () => {
		stop = ignoreEarlierPress();
		windowPointer("pointerup");
		vi.advanceTimersByTime(CLICK_ECHO_MS - 1);

		windowPointer("pointerup");
		vi.advanceTimersByTime(1);

		expect(reaches("click")).toBe(true);
	});

	it("leaves no timer once a new press stopped it", () => {
		stop = ignoreEarlierPress();
		windowPointer("pointerup");

		windowPointer("pointerdown", 2);

		expect(vi.getTimerCount()).toBe(0);
	});

	it("swallows nothing once it was stopped", () => {
		stop = ignoreEarlierPress();
		stop();

		windowPointer("pointerup");

		expect(reaches("click")).toBe(true);
		expect(reaches("contextmenu")).toBe(true);
		expect(vi.getTimerCount()).toBe(0);
	});
});

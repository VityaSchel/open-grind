// @vitest-environment jsdom

import { fireEvent, within } from "@testing-library/svelte";
import { flushSync, tick } from "svelte";
import { describe, expect, it, vi } from "vitest";

import { contextMenuEvent } from "#lib/test/context-menu.ts";
import { useHoldClock } from "#lib/test/long-press.ts";
import { runningOn } from "#lib/test/platform.ts";
import { pointerEvent } from "#lib/test/pointer.ts";
import { LONG_PRESS_DURATION_MS } from "#lib/util/long-press.ts";
import {
	audio,
	direction,
	loadVoice,
} from "./voice-message-mocks-test-helpers.svelte";
import {
	at,
	capture,
	partsOf,
	playTo,
	pointer,
	position,
	press,
	renderVoice,
	settled,
	useVoiceMessage,
	VOICE,
} from "./voice-message-test-helpers";

vi.mock(
	"./voice-player.svelte",
	async () =>
		(await import("./voice-message-mocks-test-helpers.svelte")).player,
);
vi.mock("./voice-loading", async (importOriginal) => ({
	...(await importOriginal<typeof import("./voice-loading")>()),
	loadVoice: (await import("./voice-message-mocks-test-helpers.svelte"))
		.loadVoice,
}));
vi.mock(
	"../media-renewal",
	async () =>
		(await import("./voice-message-mocks-test-helpers.svelte")).renewal,
);
vi.mock(
	"../../../message-composer/voice-message/voice-recording-keeper.svelte",
	async () =>
		(await import("./voice-message-mocks-test-helpers.svelte")).keeper,
);
vi.mock("#lib/i18n/locale-state.svelte.ts", async (importOriginal) => ({
	...(await importOriginal<
		typeof import("#lib/i18n/locale-state.svelte.ts")
	>()),
	getTextDirection: (
		await import("./voice-message-mocks-test-helpers.svelte")
	).textDirection,
}));

useVoiceMessage();

const TAP_PX = 8;

function mouseDown({
	target,
	x,
	button = 0,
	ctrlKey = false,
}: {
	target: Element;
	x: number;
	button?: number;
	ctrlKey?: boolean;
}) {
	const event = pointerEvent("pointerdown", { pointerType: "mouse", x });
	Object.defineProperties(event, {
		button: { value: button },
		ctrlKey: { value: ctrlKey },
	});
	target.dispatchEvent(event);
	flushSync();
}

function rowOf(container: HTMLElement): HTMLElement {
	const row = container.querySelector<HTMLElement>(
		'[data-slot="message"] [role="article"]',
	);
	if (row === null) throw new Error("Missing message row");
	return row;
}

describe("voice message seeking with a mouse", () => {
	it("seeks where the mouse presses and follows it until release", () => {
		const { waveform, state, time } = renderVoice();

		pointer({ target: waveform, type: "pointerdown", x: at(0.5) });

		expect(state()).toBe("paused");
		expect(position()).toBe(10_500);
		expect(time()).toBe("0:10");
		expect(capture).toHaveBeenCalledWith(1);

		pointer({ target: waveform, type: "pointermove", x: at(0.75) });

		expect(position()).toBe(15_750);

		pointer({ target: waveform, type: "pointerup", x: at(0.75) });
		pointer({ target: waveform, type: "pointermove", x: at(1) });

		expect(position()).toBe(15_750);
	});

	it("keeps a scrub that leaves the waveform within its ends", () => {
		const { waveform } = renderVoice();

		pointer({ target: waveform, type: "pointerdown", x: at(0.5) });
		pointer({ target: waveform, type: "pointermove", x: 0 });

		expect(position()).toBe(0);

		pointer({ target: waveform, type: "pointermove", x: 900 });

		expect(position()).toBe(21_000);
	});

	it("moves the playing audio and keeps it playing", async () => {
		const { play, waveform, state } = renderVoice();
		await playTo({ play, seconds: 2 });

		pointer({ target: waveform, type: "pointerdown", x: at(0.25) });

		expect(state()).toBe("playing");
		expect(audio.currentTime).toBeCloseTo(5.25);
	});

	it.each([
		["a right click", { button: 2 }],
		["a control-click", { ctrlKey: true }],
	])("leaves %s to the message menu", (_what, press) => {
		const { waveform, state } = renderVoice();

		mouseDown({ target: waveform, x: at(0.5), ...press });
		pointer({ target: waveform, type: "pointermove", x: at(0.75) });

		expect(state()).toBe("rest");
		expect(capture).not.toHaveBeenCalled();
	});

	it("measures from the right edge in a right-to-left language", () => {
		direction.current = "rtl";
		const { waveform } = renderVoice();

		pointer({ target: waveform, type: "pointerdown", x: at(0.25) });

		expect(position()).toBe(15_750);
	});
});

describe.each(["touch", "pen"])(
	"voice message seeking with a %s",
	(pointerType) => {
		function on(waveform: HTMLElement) {
			return (type: string, x: number, y = 10) =>
				pointer({ target: waveform, type, pointerType, x, y });
		}

		it("seeks only once a tap lifts", () => {
			const { waveform, state } = renderVoice();
			const touch = on(waveform);

			touch("pointerdown", at(0.5));

			expect(state()).toBe("rest");

			touch("pointerup", at(0.5));

			expect(state()).toBe("paused");
			expect(position()).toBe(10_500);
		});

		it(`scrubs once it moves ${TAP_PX} px sideways`, () => {
			const { waveform, state } = renderVoice();
			const touch = on(waveform);

			touch("pointerdown", at(0.25));
			touch("pointermove", at(0.25) + TAP_PX - 1);

			expect(state()).toBe("rest");

			touch("pointermove", at(0.25) + TAP_PX);

			expect(position()).toBeCloseTo(6650);

			touch("pointermove", at(0.75));

			expect(position()).toBe(15_750);

			touch("pointerup", at(0.75));
			touch("pointermove", at(1));

			expect(position()).toBe(15_750);
		});

		it(`still takes a move under ${TAP_PX} px up or down for a tap`, () => {
			const { waveform } = renderVoice();
			const touch = on(waveform);

			touch("pointerdown", at(0.5), 10);
			touch("pointermove", at(0.5), 10 + TAP_PX - 1);
			touch("pointerup", at(0.5), 10 + TAP_PX - 1);

			expect(position()).toBe(10_500);
		});

		it(`gives up once it moves ${TAP_PX} px mostly up or down, even when it lifts without a cancel`, () => {
			const { waveform, state } = renderVoice();
			const touch = on(waveform);

			touch("pointerdown", at(0.5), 10);
			touch("pointermove", at(0.5) + TAP_PX - 1, 10 + TAP_PX);
			touch("pointermove", at(0.5) + 40, 10 + TAP_PX);
			touch("pointerup", at(0.5) + 40, 10 + TAP_PX);

			expect(state()).toBe("rest");
		});

		it("gives up once the system opens a menu for the press", () => {
			const { waveform, state } = renderVoice();
			const touch = on(waveform);

			touch("pointerdown", at(0.5));
			waveform.dispatchEvent(contextMenuEvent({ pointerType }));
			touch("pointerup", at(0.5));

			expect(state()).toBe("rest");
		});

		describe("held down", () => {
			useHoldClock();

			it("seeks when it lifts just before a long press", () => {
				const { waveform } = renderVoice();
				const touch = on(waveform);

				touch("pointerdown", at(0.5));
				vi.advanceTimersByTime(LONG_PRESS_DURATION_MS - 1);
				touch("pointerup", at(0.5));

				expect(position()).toBe(10_500);
			});

			it("never seeks when a long press lifts", () => {
				const { waveform, state } = renderVoice();
				const touch = on(waveform);

				touch("pointerdown", at(0.5));
				vi.advanceTimersByTime(LONG_PRESS_DURATION_MS);
				touch("pointerup", at(0.5));

				expect(state()).toBe("rest");
			});
		});
	},
);

describe("voice message scrubbing on a touch screen", () => {
	function scrub(pointerType: string) {
		const { waveform } = renderVoice();
		const move = (type: string, x: number) =>
			pointer({ target: waveform, type, pointerType, x });
		move("pointerdown", at(0.25));
		expect(capture).not.toHaveBeenCalled();
		move("pointermove", at(0.5));
		expect(position()).toBe(10_500);
	}

	it("holds on to a scrubbing pen", () => {
		scrub("pen");

		expect(capture).toHaveBeenCalledExactlyOnceWith(1);
	});

	it("leaves a scrubbing finger to the browser", () => {
		scrub("touch");

		expect(capture).not.toHaveBeenCalled();
	});

	it("keeps a drag on the waveform from replying to the message", () => {
		runningOn("android");
		const onReply = vi.fn();
		const { waveform } = renderVoice({ onReply });
		const touch = (type: string, x: number) =>
			pointer({ target: waveform, type, pointerType: "touch", x });

		touch("pointerdown", at(0));
		touch("pointermove", at(0) + 80);
		touch("pointerup", at(0) + 80);

		expect(onReply).not.toHaveBeenCalled();
		expect(position()).toBeGreaterThan(0);
	});

	it("still replies to a swipe that starts on the play button", () => {
		runningOn("android");
		const onReply = vi.fn();
		const { play } = renderVoice({ onReply });
		const touch = (type: string, x: number) =>
			pointer({ target: play, type, pointerType: "touch", x });

		touch("pointerdown", 10);
		touch("pointermove", 90);
		touch("pointerup", 90);

		expect(onReply).toHaveBeenCalledOnce();
	});
});

describe("voice message presses held on iOS", () => {
	useHoldClock();

	async function menuOpened(row: HTMLElement): Promise<boolean> {
		await tick();
		return row.style.visibility === "hidden";
	}

	it("opens the message menu from a finger held on the waveform without seeking", async () => {
		runningOn("ios");
		const { container, waveform, state } = renderVoice({
			onDelete: vi.fn(),
		});
		const touch = (type: string) =>
			pointer({
				target: waveform,
				type,
				pointerType: "touch",
				x: at(0.5),
			});

		touch("pointerdown");
		vi.advanceTimersByTime(LONG_PRESS_DURATION_MS);

		expect(await menuOpened(rowOf(container))).toBe(true);

		touch("pointerup");

		expect(state()).toBe("rest");
	});

	it("keeps the message menu shut once a finger scrubs the waveform", async () => {
		runningOn("ios");
		const { container, waveform } = renderVoice({ onDelete: vi.fn() });
		const touch = (type: string, x: number) =>
			pointer({ target: waveform, type, pointerType: "touch", x });

		touch("pointerdown", at(0.25));
		touch("pointermove", at(0.25) + TAP_PX + 2);
		vi.advanceTimersByTime(LONG_PRESS_DURATION_MS);

		expect(await menuOpened(rowOf(container))).toBe(false);
		expect(position()).toBeCloseTo(7000);
	});
});

describe("voice message double clicks", () => {
	function doubleClick(target: Element): MouseEvent {
		const event = new MouseEvent("dblclick", {
			bubbles: true,
			cancelable: true,
		});
		target.dispatchEvent(event);
		return event;
	}

	it("leaves a double click on the play button out of replying to the message", async () => {
		const onReply = vi.fn();
		const { play } = renderVoice({ onReply });

		await fireEvent.dblClick(play);

		expect(onReply).not.toHaveBeenCalled();
	});

	it("leaves a double click on the waveform out of replying to the message", () => {
		const onReply = vi.fn();
		const { waveform } = renderVoice({ onReply });

		for (let click = 0; click < 2; click += 1) {
			pointer({ target: waveform, type: "pointerdown", x: at(0.5) });
			pointer({ target: waveform, type: "pointerup", x: at(0.5) });
		}
		const event = doubleClick(waveform);

		expect(event.defaultPrevented).toBe(true);
		expect(onReply).not.toHaveBeenCalled();
	});

	it("never replies or reacts to a double tap on the waveform", () => {
		runningOn("android");
		const onReply = vi.fn();
		const onReact = vi.fn();
		const { waveform } = renderVoice({ onReply, onReact });
		const touch = (type: string) =>
			pointer({
				target: waveform,
				type,
				pointerType: "touch",
				x: at(0.5),
			});

		for (let tap = 0; tap < 2; tap += 1) {
			touch("pointerdown");
			touch("pointerup");
		}
		doubleClick(waveform);

		expect(onReply).not.toHaveBeenCalled();
		expect(onReact).not.toHaveBeenCalled();
	});

	it("never reacts to a double tap on the play button", async () => {
		runningOn("android");
		const onReply = vi.fn();
		const onReact = vi.fn();
		const { play, state } = renderVoice({ onReply, onReact });

		for (let tap = 0; tap < 2; tap += 1) {
			play.dispatchEvent(pointerEvent("pointerdown"));
			play.dispatchEvent(pointerEvent("pointerup"));
			await fireEvent.click(play);
		}
		const event = doubleClick(play);
		await settled();

		expect(state()).toBe("paused");
		expect(event.defaultPrevented).toBe(true);
		expect(onReact).not.toHaveBeenCalled();
		expect(onReply).not.toHaveBeenCalled();
	});
});

describe("voice message seeking with the keyboard", () => {
	it("steps a twentieth of the length with the left and right arrows and the page keys", () => {
		const { waveform } = renderVoice();
		const steps = [
			["ArrowRight", 1050],
			["PageUp", 2100],
			["ArrowLeft", 1050],
			["PageDown", 0],
		] as const;

		for (const [key, positionMs] of steps) {
			const event = press({ target: waveform, key });
			expect(event.defaultPrevented).toBe(true);
			expect(position()).toBeCloseTo(positionMs);
		}
	});

	it("leaves the up and down arrows to the message list", () => {
		const { waveform, state } = renderVoice();
		const reached: string[] = [];
		const listen = (event: KeyboardEvent) => reached.push(event.key);
		document.addEventListener("keydown", listen);

		const up = press({ target: waveform, key: "ArrowUp" });
		const down = press({ target: waveform, key: "ArrowDown" });

		expect(up.defaultPrevented).toBe(false);
		expect(down.defaultPrevented).toBe(false);
		expect(state()).toBe("rest");

		press({ target: waveform, key: "ArrowRight" });
		document.removeEventListener("keydown", listen);

		expect(reached).toEqual(["ArrowUp", "ArrowDown"]);
		expect(position()).toBeCloseTo(1050);
	});

	it("keeps the keys it handles from the message list around it", () => {
		const { waveform } = renderVoice();
		const listReached: string[] = [];
		const list = waveform.closest(
			'[data-slot="message-bubble"]',
		)!.parentElement!;
		list.addEventListener("keydown", (event) => {
			if (!event.defaultPrevented) listReached.push(event.key);
		});

		for (const key of [
			"ArrowRight",
			"ArrowLeft",
			"Home",
			"End",
			"PageUp",
			"PageDown",
			"ArrowUp",
		])
			press({ target: waveform, key });

		expect(listReached).toEqual(["ArrowUp"]);
	});

	it("steps at least a second through a short message", () => {
		const { waveform, time } = renderVoice({ body: { length: 7400 } });

		press({ target: waveform, key: "ArrowRight" });

		expect(position()).toBe(1000);
		expect(time()).toBe("0:01");
	});

	it("jumps to the ends and never steps past them", () => {
		const { waveform } = renderVoice();

		press({ target: waveform, key: "End" });
		expect(position()).toBe(21_000);

		press({ target: waveform, key: "ArrowRight" });
		expect(position()).toBe(21_000);

		press({ target: waveform, key: "Home" });
		expect(position()).toBe(0);

		press({ target: waveform, key: "ArrowLeft" });
		expect(position()).toBe(0);
	});

	it("mirrors left and right but not the page keys in a right-to-left language", () => {
		direction.current = "rtl";
		const { waveform } = renderVoice();

		press({ target: waveform, key: "ArrowLeft" });
		expect(position()).toBeCloseTo(1050);

		press({ target: waveform, key: "ArrowRight" });
		expect(position()).toBe(0);

		press({ target: waveform, key: "PageUp" });
		expect(position()).toBeCloseTo(1050);
	});

	it("leaves other keys alone", () => {
		const { waveform, state } = renderVoice();

		const event = press({ target: waveform, key: "Enter" });

		expect(event.defaultPrevented).toBe(false);
		expect(state()).toBe("rest");
	});
});

describe("voice message in the message menu", () => {
	async function openMenu(container: HTMLElement) {
		within(container)
			.getByRole("button", { name: "Message actions" })
			.click();
		await tick();
		const copy = document.querySelector<HTMLElement>(`dialog ${VOICE}`);
		if (copy === null) throw new Error("Missing voice message copy");
		return partsOf(copy);
	}

	it("keeps the copy inert and unable to play or seek", async () => {
		const { container, voice, state } = renderVoice({ onDelete: vi.fn() });
		const copy = await openMenu(container);

		expect(copy.voice.inert).toBe(true);
		expect(voice.inert).toBe(false);
		expect(copy.play.getAttribute("aria-disabled")).toBe("true");
		expect(copy.waveform.getAttribute("aria-disabled")).toBe("true");

		await fireEvent.click(copy.play);
		await settled();
		pointer({ target: copy.waveform, type: "pointerdown", x: at(0.5) });
		press({ target: copy.waveform, key: "End" });

		expect(state()).toBe("rest");
		expect(loadVoice).not.toHaveBeenCalled();
	});

	it("keeps playing while the menu opens and closes", async () => {
		const { container, play, state } = renderVoice({ onDelete: vi.fn() });
		await playTo({ play, seconds: 3 });
		const copy = await openMenu(container);

		expect(copy.state()).toBe("playing");
		expect(copy.play.getAttribute("aria-disabled")).toBe("false");

		document.querySelector("dialog")?.close();
		await vi.waitFor(() =>
			expect(document.querySelector(`dialog ${VOICE}`)).toBeNull(),
		);

		expect(state()).toBe("playing");
	});
});

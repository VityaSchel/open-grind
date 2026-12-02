// @vitest-environment jsdom

import { fireEvent, within } from "@testing-library/svelte";
import { flushSync } from "svelte";
import { describe, expect, it, vi } from "vitest";

import type { LoadedVoice } from "./voice-loading";
import { VoiceLoadError } from "./voice-loading";
import {
	audio,
	direction,
	loadVoice,
	recording,
	renew,
} from "./voice-message-mocks-test-helpers.svelte";
import {
	at,
	BAR_COUNT,
	DIM,
	KEY,
	LIST_URL,
	LOADED,
	nextFrame,
	observerOf,
	PAUSE,
	PLAY,
	playTo,
	pointer,
	position,
	press,
	renderVoice,
	RENEWED_URL,
	revealVoices,
	settled,
	solidBars,
	splitAt,
	useVoiceMessage,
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

const MESSAGE_CELL =
	'a[href], button, [role="slider"]:not([aria-disabled="true"])';

function cellSlots(container: HTMLElement): (string | undefined)[] {
	const row = container.querySelector('[role="article"]');
	return [...(row?.querySelectorAll<HTMLElement>(MESSAGE_CELL) ?? [])].map(
		(cell) => cell.dataset.slot,
	);
}

describe("voice message loading", () => {
	it("loads nothing until the bubble scrolls into view", async () => {
		renderVoice();
		await settled();

		expect(loadVoice).not.toHaveBeenCalled();

		revealVoices();
		await settled();

		expect(loadVoice).toHaveBeenCalledExactlyOnceWith({
			key: KEY,
			url: LIST_URL,
			contentType: "audio/aac",
			keep: expect.any(Function),
		});
	});

	it("watches the viewport for the bubble, not a scroller around it", () => {
		const scroller = document.createElement("div");
		scroller.style.overflowY = "auto";
		document.body.append(scroller);
		const { voice } = renderVoice({ target: scroller });

		expect(observerOf(voice)?.root).toBeNull();
		scroller.remove();
	});

	it("loads nothing for a message that cannot be played yet, even in view", async () => {
		renderVoice({ status: "pending" });

		revealVoices();
		await settled();

		expect(loadVoice).not.toHaveBeenCalled();
	});

	it("renews the chat once when the link has expired and loads the renewed link", async () => {
		vi.spyOn(console, "error").mockImplementation(() => {});
		loadVoice.mockRejectedValue(
			new VoiceLoadError({ remedy: "renew", cause: new Error("403") }),
		);
		const voice = renderVoice();

		revealVoices();
		await vi.waitFor(() => expect(renew).toHaveBeenCalledOnce());

		await voice.renew(RENEWED_URL);
		await settled();

		expect(loadVoice).toHaveBeenCalledTimes(2);
		expect(loadVoice).toHaveBeenLastCalledWith(
			expect.objectContaining({ key: KEY, url: RENEWED_URL }),
		);
		expect(renew).toHaveBeenCalledOnce();
	});

	it("loads the renewed link once it arrives after a successful load", async () => {
		const voice = renderVoice();
		revealVoices();
		await settled();

		await voice.renew(RENEWED_URL);
		await settled();

		expect(loadVoice).toHaveBeenCalledTimes(2);
		expect(loadVoice).toHaveBeenLastCalledWith(
			expect.objectContaining({ url: RENEWED_URL }),
		);
		expect(renew).not.toHaveBeenCalled();
	});

	it("does not renew the chat for a failure a new link cannot fix", async () => {
		vi.spyOn(console, "error").mockImplementation(() => {});
		loadVoice.mockRejectedValue(
			new VoiceLoadError({
				remedy: "retry",
				cause: new Error("offline"),
			}),
		);
		renderVoice();

		revealVoices();
		await settled();

		expect(loadVoice).toHaveBeenCalledOnce();
		expect(renew).not.toHaveBeenCalled();
	});
});

describe("voice message time", () => {
	it("shows the length, rounded, at rest", () => {
		const { time } = renderVoice({ body: { length: 7600 } });

		expect(time()).toBe("0:08");
	});

	it.each([null, 0, -1])(
		"falls back to the decoded duration when the message says its length is %s",
		async (length) => {
			loadVoice.mockResolvedValue({ ...LOADED, durationMs: 12_400 });
			const { time, bubble, waveform } = renderVoice({
				body: { length },
			});

			expect(time()).toBe("0:00");
			expect(bubble.style.width).toBe("160px");
			expect(waveform.getAttribute("aria-disabled")).toBe("true");

			revealVoices();
			await settled();

			expect(time()).toBe("0:12");
			expect(bubble.style.width).toBe("244px");
			expect(waveform.getAttribute("aria-disabled")).toBe("false");
			expect(waveform.getAttribute("aria-valuemax")).toBe("12");
		},
	);

	it("shows the position, floored, while playing and paused", async () => {
		const { play, time, state } = renderVoice({ body: { length: 7600 } });

		await playTo({ play, seconds: 7.4 });

		expect(state()).toBe("playing");
		expect(time()).toBe("0:07");

		await fireEvent.click(play);

		expect(state()).toBe("paused");
		expect(time()).toBe("0:07");
	});

	it("shows the length again once the message plays to the end", async () => {
		loadVoice.mockResolvedValue({ ...LOADED, durationMs: 7600 });
		const { play, time, state } = renderVoice({ body: { length: 7600 } });
		await playTo({ play, seconds: 7.6 });

		audio.dispatchEvent(new Event("ended"));
		flushSync();

		expect(state()).toBe("rest");
		expect(time()).toBe("0:08");
	});
});

describe("voice message play button", () => {
	it("offers to play at rest", () => {
		const { play, voice, waveform } = renderVoice();

		expect(play.getAttribute("aria-label")).toBe(PLAY.name);
		expect(play.getAttribute("aria-disabled")).toBe("false");
		expect(waveform.getAttribute("aria-disabled")).toBe("false");
		expect(within(voice).queryByRole("status")).toBeNull();
	});

	it("keeps the play icon the same way round in a right-to-left language", () => {
		direction.current = "rtl";
		const { play } = renderVoice();

		expect(play.querySelector("svg")).not.toBeNull();
		expect(play.querySelector('[class*="rtl:"]')).toBeNull();
	});

	it("offers to pause from the tap on, without a spinner while the audio starts", async () => {
		const pending = Promise.withResolvers<LoadedVoice>();
		loadVoice.mockReturnValue(pending.promise);
		const { play, voice, state } = renderVoice();

		await fireEvent.click(play);

		expect(state()).toBe("loading");
		expect(play.getAttribute("aria-label")).toBe(PAUSE.name);
		expect(within(voice).queryByRole("status")).toBeNull();
		expect(play.querySelector("svg")).not.toBeNull();

		pending.resolve(LOADED);
		await settled();

		expect(state()).toBe("playing");
		expect(play.getAttribute("aria-label")).toBe(PAUSE.name);
		expect(within(voice).queryByRole("status")).toBeNull();
		expect(play.querySelector("svg")).not.toBeNull();
		expect(audio.src).toBe(LOADED.src);
		expect(audio.play).toHaveBeenCalledOnce();
	});

	it("pauses and resumes from where it paused", async () => {
		const { play, state } = renderVoice();
		await playTo({ play, seconds: 4.2 });

		await fireEvent.click(play);

		expect(state()).toBe("paused");
		expect(play.getAttribute("aria-label")).toBe(PLAY.name);

		audio.currentTime = 0;
		await fireEvent.click(play);
		await settled();

		expect(state()).toBe("playing");
		expect(audio.currentTime).toBeCloseTo(4.2);
	});

	it("puts itself back to rest when another voice message starts", async () => {
		const first = renderVoice();
		const second = renderVoice({ body: { mediaId: 900_002 } });
		await playTo({ play: first.play, seconds: 6 });

		await fireEvent.click(second.play);
		await settled();

		expect(second.state()).toBe("playing");
		expect(first.state()).toBe("rest");
		expect(first.time()).toBe("0:21");
		expect(first.play.getAttribute("aria-label")).toBe(PLAY.name);
	});

	it("plays from where the waveform was pressed at rest", async () => {
		const { play, waveform, state } = renderVoice();
		pointer({ target: waveform, type: "pointerdown", x: at(0.5) });
		pointer({ target: waveform, type: "pointerup", x: at(0.5) });

		await fireEvent.click(play);
		await settled();

		expect(state()).toBe("playing");
		expect(audio.currentTime).toBeCloseTo(10.5);
	});

	it("plays from where the waveform was pressed while the audio loaded", async () => {
		const pending = Promise.withResolvers<LoadedVoice>();
		loadVoice.mockReturnValue(pending.promise);
		const { play, waveform, state } = renderVoice();
		await fireEvent.click(play);

		pointer({ target: waveform, type: "pointerdown", x: at(0.5) });
		pointer({ target: waveform, type: "pointerup", x: at(0.5) });
		pending.resolve(LOADED);
		await settled();

		expect(state()).toBe("playing");
		expect(audio.currentTime).toBeCloseTo(10.5);
		expect(position()).toBe(10_500);
	});

	it("stays paused when pause is pressed before the audio arrives", async () => {
		const pending = Promise.withResolvers<LoadedVoice>();
		loadVoice.mockReturnValue(pending.promise);
		const { play, state } = renderVoice();
		await fireEvent.click(play);

		await fireEvent.click(play);
		pending.resolve(LOADED);
		await settled();

		expect(state()).toBe("paused");
		expect(play.getAttribute("aria-label")).toBe(PLAY.name);
		expect(audio.play).not.toHaveBeenCalled();
	});

	it.each(["pending", "error"] as const)(
		"cannot be played or sought while %s",
		async (status) => {
			const { play, waveform, state } = renderVoice({
				status,
				isOut: true,
			});

			expect(play.getAttribute("aria-disabled")).toBe("true");
			expect(play.hasAttribute("disabled")).toBe(false);
			expect(waveform.getAttribute("aria-disabled")).toBe("true");

			await fireEvent.click(play);
			await settled();
			pointer({ target: waveform, type: "pointerdown", x: at(0.5) });
			press({ target: waveform, key: "End" });

			expect(state()).toBe("rest");
			expect(loadVoice).not.toHaveBeenCalled();
		},
	);

	it.each([
		["a link", { url: "" }],
		["a media id", { mediaId: 0 }],
	])("cannot be played without %s", async (_what, body) => {
		const { play, state } = renderVoice({ body });

		expect(play.getAttribute("aria-disabled")).toBe("true");

		await fireEvent.click(play);
		await settled();

		expect(state()).toBe("rest");
		expect(loadVoice).not.toHaveBeenCalled();
	});

	it.each(["starting", "holding", "locked"])(
		"cannot be played while a voice recording is %s",
		async (phase) => {
			recording.phase = phase;
			const { play, state } = renderVoice();

			expect(play.getAttribute("aria-disabled")).toBe("true");

			await fireEvent.click(play);
			await settled();

			expect(state()).toBe("rest");
			expect(audio.play).not.toHaveBeenCalled();
		},
	);

	it("pauses when a voice recording starts and comes back once it ends", async () => {
		const { play, state } = renderVoice();
		await playTo({ play, seconds: 3 });

		recording.phase = "starting";
		flushSync();

		expect(state()).toBe("paused");
		expect(play.getAttribute("aria-disabled")).toBe("true");

		recording.phase = "idle";
		flushSync();

		expect(state()).toBe("paused");
		expect(play.getAttribute("aria-disabled")).toBe("false");
	});

	it.each([
		[
			"loading",
			async (play: HTMLButtonElement) => {
				loadVoice.mockReturnValue(new Promise(() => {}));
				await fireEvent.click(play);
			},
		],
		["playing", (play: HTMLButtonElement) => playTo({ play, seconds: 2 })],
	])(
		"can still be paused while %s once it could no longer start",
		async (status, start) => {
			const voice = renderVoice();
			await start(voice.play);

			await voice.renew("");

			expect(voice.state()).toBe(status);
			expect(voice.play.getAttribute("aria-disabled")).toBe("false");

			await fireEvent.click(voice.play);

			expect(voice.state()).toBe("paused");
			expect(voice.play.getAttribute("aria-disabled")).toBe("true");
		},
	);
});

describe("voice message waveform", () => {
	it("draws a dim dot for every bar while the waveform loads", () => {
		const { bars } = renderVoice();

		expect(bars()).toHaveLength(BAR_COUNT);
		for (const bar of bars()) {
			expect(bar.classList.contains(DIM)).toBe(true);
			expect(bar.style.height).toBe("3px");
		}
	});

	it("draws every bar solid at rest, as loud as the audio", async () => {
		const { bars } = renderVoice();

		revealVoices();
		await settled();

		expect(solidBars(bars())).toEqual(splitAt(BAR_COUNT));
		expect(bars()[0]?.style.height).toBe("4px");
		expect(bars().at(-1)?.style.height).toBe("20px");
	});

	it("dims the bars after the position while playing and paused", async () => {
		const { play, bars } = renderVoice();

		await playTo({ play, seconds: 10.5 });

		expect(solidBars(bars())).toEqual(splitAt(12));

		audio.currentTime = 15.75;
		nextFrame();

		expect(solidBars(bars())).toEqual(splitAt(18));

		await fireEvent.click(play);

		expect(solidBars(bars())).toEqual(splitAt(18));
	});

	it.each([
		{ lengthMs: 2000, width: "194px" },
		{ lengthMs: 7500, width: "225px" },
		{ lengthMs: 30_000, width: "290px" },
		{ lengthMs: 120_000, width: "290px" },
	])(
		"makes the bubble $width wide for $lengthMs ms",
		({ lengthMs, width }) => {
			const { bubble, voice } = renderVoice({
				body: { length: lengthMs },
			});

			expect(bubble.style.width).toBe(width);
			expect(bubble.classList.contains("max-w-full")).toBe(true);
			expect(bubble.classList.contains("max-w-100")).toBe(false);
			expect(voice.style.width).toBe("");
		},
	);

	it("leaves the focus ring of the waveform to the app's focus styles", () => {
		const { waveform } = renderVoice();

		expect(waveform.classList.contains("outline-none")).toBe(false);
	});

	it.each([
		{
			side: "an incoming",
			isOut: false,
			cells: [
				"voice-message-play",
				"voice-message-waveform",
				"message-actions",
			],
		},
		{
			side: "an outgoing",
			isOut: true,
			cells: [
				"message-actions",
				"voice-message-play",
				"voice-message-waveform",
			],
		},
	])(
		"lets the message list reach the waveform of $side message after its play button",
		({ isOut, cells }) => {
			const { container } = renderVoice({ isOut, onDelete: vi.fn() });

			expect(cellSlots(container)).toEqual(cells);
		},
	);

	it("leaves the waveform of a message still sending out of the message list's reach", () => {
		const { container } = renderVoice({
			isOut: true,
			status: "pending",
			onDelete: vi.fn(),
		});

		expect(cellSlots(container)).toEqual([
			"message-actions",
			"voice-message-play",
		]);
	});

	it("describes the position to assistive technology", () => {
		const { waveform } = renderVoice();

		pointer({ target: waveform, type: "pointerdown", x: at(0.5) });

		expect(waveform.getAttribute("role")).toBe("slider");
		expect(waveform.getAttribute("aria-valuemin")).toBe("0");
		expect(waveform.getAttribute("aria-valuemax")).toBe("21");
		expect(waveform.getAttribute("aria-valuenow")).toBe("10");
		expect(waveform.getAttribute("aria-valuetext")).toBe("0:10 of 0:21");
	});
});

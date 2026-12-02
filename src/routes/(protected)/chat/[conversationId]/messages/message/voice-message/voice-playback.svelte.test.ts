import { flushSync } from "svelte";
import { beforeEach, describe, expect, it, type Mock, vi } from "vitest";

import { describeMediaError } from "#lib/platform/media-failure.ts";
import {
	type AudioLike,
	VoicePlayback,
	type VoiceSource,
	type VoiceStatus,
} from "./voice-playback.svelte";

class FakeAudio {
	src = "";
	currentTime = 0;
	error: MediaError | null = null;
	paused = true;
	readonly play = vi.fn<() => Promise<void>>(() => {
		this.paused = false;
		return Promise.resolve();
	});
	readonly pause = vi.fn(() => {
		this.paused = true;
	});
	readonly load = vi.fn();
	readonly removeAttribute = vi.fn((name: string) => {
		if (name === "src") this.src = "";
	});
	readonly #listeners = new Map<string, (() => void)[]>();

	addEventListener(type: string, listener: () => void): void {
		this.#listeners.set(type, [
			...(this.#listeners.get(type) ?? []),
			listener,
		]);
	}

	fire(type: "ended" | "pause" | "error"): void {
		for (const listener of this.#listeners.get(type) ?? []) listener();
	}
}

let audio: FakeAudio;
let createAudio: Mock<() => AudioLike>;
let onFailure: Mock<(error: unknown) => void>;
let frames: Map<number, () => void>;
let lastFrame: number;
let playback: VoicePlayback;

const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

function sourceOf(src: string) {
	return vi.fn<VoiceSource>(() => Promise.resolve(src));
}

function pendingSource() {
	const loaded = Promise.withResolvers<string>();
	return { loaded, source: vi.fn<VoiceSource>(() => loaded.promise) };
}

function runFrame(): void {
	const due = [...frames.values()];
	frames.clear();
	for (const run of due) run();
}

function statuses(...keys: string[]): VoiceStatus[] {
	return keys.map((key) => playback.statusOf(key));
}

async function playing({
	key,
	source = sourceOf(`blob:${key}`),
}: {
	key: string;
	source?: Mock<VoiceSource>;
}) {
	await playback.play({ key, source });
	return source;
}

beforeEach(() => {
	audio = new FakeAudio();
	createAudio = vi.fn(() => audio as unknown as AudioLike);
	onFailure = vi.fn();
	frames = new Map();
	lastFrame = 0;
	playback = new VoicePlayback({
		createAudio,
		requestFrame: (run) => {
			lastFrame++;
			frames.set(lastFrame, run);
			return lastFrame;
		},
		cancelFrame: (frame) => frames.delete(frame),
		onFailure,
	});
});

describe("playing", () => {
	it("starts at rest without an element", () => {
		expect(playback.statusOf("a")).toBe("rest");
		expect(playback.positionOf("a")).toBe(0);
		expect(playback.playing).toBe(false);
		expect(createAudio).not.toHaveBeenCalled();
	});

	it("loads the source, then plays it from the start", async () => {
		const { loaded, source } = pendingSource();
		void playback.play({ key: "a", source });
		expect(playback.statusOf("a")).toBe("loading");
		expect(playback.playing).toBe(false);
		expect(audio.play).not.toHaveBeenCalled();

		loaded.resolve("blob:a");
		await settle();

		expect(audio.src).toBe("blob:a");
		expect(audio.currentTime).toBe(0);
		expect(audio.play).toHaveBeenCalledOnce();
		expect(playback.statusOf("a")).toBe("playing");
		expect(playback.playing).toBe(true);
	});

	it("uses one element for every voice message", async () => {
		await playing({ key: "a" });
		await playing({ key: "b" });
		await playing({ key: "a" });
		expect(createAudio).toHaveBeenCalledOnce();
	});

	it("plays one voice message at a time", async () => {
		await playing({ key: "a" });
		audio.currentTime = 3;
		const { loaded, source } = pendingSource();
		void playback.play({ key: "b", source });

		expect(statuses("a", "b")).toEqual(["rest", "loading"]);
		expect(audio.pause).toHaveBeenCalledOnce();

		loaded.resolve("blob:b");
		await settle();

		expect(statuses("a", "b")).toEqual(["rest", "playing"]);
		expect(playback.positionOf("a")).toBe(0);
		expect(audio.src).toBe("blob:b");
		expect(audio.currentTime).toBe(0);
	});

	it("starts a voice message over after another one played", async () => {
		const source = await playing({ key: "a" });
		audio.currentTime = 3;
		runFrame();
		await playing({ key: "b" });
		await playback.play({ key: "a", source });

		expect(source).toHaveBeenCalledTimes(2);
		expect(audio.src).toBe("blob:a");
		expect(audio.currentTime).toBe(0);
		expect(playback.positionOf("a")).toBe(0);
	});

	it("ignores another play while it loads or plays", async () => {
		const { loaded, source } = pendingSource();
		void playback.play({ key: "a", source });
		void playback.play({ key: "a", source });
		loaded.resolve("blob:a");
		await settle();
		await playback.play({ key: "a", source });

		expect(source).toHaveBeenCalledOnce();
		expect(audio.play).toHaveBeenCalledOnce();
		expect(playback.statusOf("a")).toBe("playing");
	});

	it("does not let an earlier play that loads later take the element over", async () => {
		const slow = pendingSource();
		void playback.play({ key: "a", source: slow.source });
		await playing({ key: "b" });

		slow.loaded.resolve("blob:a");
		await settle();

		expect(statuses("a", "b")).toEqual(["rest", "playing"]);
		expect(audio.src).toBe("blob:b");
		expect(audio.play).toHaveBeenCalledOnce();
	});

	it("does not play an earlier voice message that loads after another one was started", async () => {
		const first = pendingSource();
		const second = pendingSource();
		void playback.play({ key: "a", source: first.source });
		void playback.play({ key: "b", source: second.source });

		first.loaded.resolve("blob:a");
		await settle();
		expect(statuses("a", "b")).toEqual(["rest", "loading"]);
		expect(audio.play).not.toHaveBeenCalled();

		second.loaded.resolve("blob:b");
		await settle();
		expect(statuses("a", "b")).toEqual(["rest", "playing"]);
		expect(audio.src).toBe("blob:b");
		expect(audio.play).toHaveBeenCalledOnce();
	});
});

describe("pausing and resuming", () => {
	it("pauses where the element is", async () => {
		await playing({ key: "a" });
		audio.currentTime = 3.2;
		playback.pause();

		expect(audio.pause).toHaveBeenCalledOnce();
		expect(playback.statusOf("a")).toBe("paused");
		expect(playback.positionOf("a")).toBe(3200);
		expect(playback.playing).toBe(false);
	});

	it("resumes from where it paused without loading again", async () => {
		const source = await playing({ key: "a" });
		audio.currentTime = 3.2;
		playback.pause();
		audio.currentTime = 0;
		await playback.play({ key: "a", source });

		expect(source).toHaveBeenCalledOnce();
		expect(audio.currentTime).toBe(3.2);
		expect(audio.play).toHaveBeenCalledTimes(2);
		expect(playback.statusOf("a")).toBe("playing");
		expect(playback.positionOf("a")).toBe(3200);
	});

	it("cancels the start when paused while it loads", async () => {
		const { loaded, source } = pendingSource();
		void playback.play({ key: "a", source });
		playback.pause();

		expect(playback.statusOf("a")).toBe("paused");
		expect(playback.positionOf("a")).toBe(0);

		loaded.resolve("blob:a");
		await settle();

		expect(audio.play).not.toHaveBeenCalled();
		expect(playback.statusOf("a")).toBe("paused");
		expect(onFailure).not.toHaveBeenCalled();
	});

	it("cancels the start when paused while the element starts", async () => {
		const started = Promise.withResolvers<void>();
		audio.play.mockReturnValueOnce(started.promise);
		void playback.play({ key: "a", source: sourceOf("blob:a") });
		await settle();
		playback.pause();

		started.reject(new DOMException("Interrupted by pause", "AbortError"));
		await settle();

		expect(playback.statusOf("a")).toBe("paused");
		expect(onFailure).not.toHaveBeenCalled();
		expect(frames.size).toBe(0);
	});

	it("does nothing when nothing plays", () => {
		playback.pause();
		expect(playback.statusOf("a")).toBe("rest");
		expect(createAudio).not.toHaveBeenCalled();
	});

	it("pauses when the element pauses by itself", async () => {
		await playing({ key: "a" });
		audio.currentTime = 1.75;
		audio.fire("pause");

		expect(playback.statusOf("a")).toBe("paused");
		expect(playback.positionOf("a")).toBe(1750);
		expect(frames.size).toBe(0);
	});

	it("ignores a pause from the element while it loads", async () => {
		await playing({ key: "a" });
		void playback.play({ key: "b", source: pendingSource().source });
		audio.fire("pause");

		expect(statuses("a", "b")).toEqual(["rest", "loading"]);
	});

	it("ignores a pause from the element once it is paused", async () => {
		await playing({ key: "a" });
		audio.currentTime = 2;
		playback.pause();
		audio.currentTime = 5;
		audio.fire("pause");

		expect(playback.statusOf("a")).toBe("paused");
		expect(playback.positionOf("a")).toBe(2000);
	});
});

describe("following the position", () => {
	it("follows the element on every animation frame while it plays", async () => {
		await playing({ key: "a" });
		audio.currentTime = 1.5;
		runFrame();
		expect(playback.positionOf("a")).toBe(1500);

		audio.currentTime = 2.25;
		runFrame();
		expect(playback.positionOf("a")).toBe(2250);
		expect(frames.size).toBe(1);
	});

	it.each([
		["paused", () => playback.pause()],
		["stopped", () => playback.stop()],
	])("stops following once %s", async (_how, end) => {
		await playing({ key: "a" });
		end();
		expect(frames.size).toBe(0);
	});

	it("ignores a frame that was already due when it paused", async () => {
		await playing({ key: "a" });
		audio.currentTime = 2;
		const due = [...frames.values()];
		playback.pause();
		audio.currentTime = 9;
		for (const run of due) run();

		expect(playback.positionOf("a")).toBe(2000);
		expect(frames.size).toBe(0);
	});

	it("gives no position to the voice messages that are not playing", async () => {
		await playing({ key: "a" });
		audio.currentTime = 4;
		runFrame();
		expect(playback.positionOf("b")).toBe(0);
		expect(playback.statusOf("b")).toBe("rest");
	});
});

describe("seeking", () => {
	it("moves the element when the voice message is playing", async () => {
		await playing({ key: "a" });
		playback.seek({ key: "a", positionMs: 5000 });

		expect(audio.currentTime).toBe(5);
		expect(playback.positionOf("a")).toBe(5000);
		expect(playback.statusOf("a")).toBe("playing");
	});

	it("moves the element of a paused voice message without playing it", async () => {
		await playing({ key: "a" });
		playback.pause();
		playback.seek({ key: "a", positionMs: 1000 });

		expect(audio.currentTime).toBe(1);
		expect(playback.statusOf("a")).toBe("paused");
		expect(playback.positionOf("a")).toBe(1000);
		expect(audio.play).toHaveBeenCalledOnce();
	});

	it("holds another voice message paused where it was sought, without loading it", async () => {
		await playing({ key: "a" });
		playback.seek({ key: "b", positionMs: 4000 });

		expect(statuses("a", "b")).toEqual(["rest", "paused"]);
		expect(playback.positionOf("b")).toBe(4000);
		expect(audio.pause).toHaveBeenCalledOnce();
		expect(audio.src).toBe("blob:a");
	});

	it("needs no element to seek before anything played", () => {
		playback.seek({ key: "b", positionMs: 4000 });

		expect(playback.statusOf("b")).toBe("paused");
		expect(createAudio).not.toHaveBeenCalled();
	});

	it("plays from where it was sought before it loaded", async () => {
		playback.seek({ key: "b", positionMs: 4000 });
		const source = await playing({ key: "b" });

		expect(source).toHaveBeenCalledOnce();
		expect(audio.src).toBe("blob:b");
		expect(audio.currentTime).toBe(4);
		expect(playback.statusOf("b")).toBe("playing");
		expect(playback.positionOf("b")).toBe(4000);
	});

	it("plays from where it was sought while it loaded", async () => {
		const { loaded, source } = pendingSource();
		void playback.play({ key: "a", source });
		playback.seek({ key: "a", positionMs: 6000 });
		expect(playback.positionOf("a")).toBe(6000);

		loaded.resolve("blob:a");
		await settle();

		expect(audio.currentTime).toBe(6);
		expect(playback.statusOf("a")).toBe("playing");
		expect(playback.positionOf("a")).toBe(6000);
	});

	it("does not move the element while it holds another voice message", async () => {
		await playing({ key: "a" });
		audio.currentTime = 2;
		playback.seek({ key: "b", positionMs: 4000 });
		playback.seek({ key: "b", positionMs: 5000 });

		expect(audio.currentTime).toBe(2);
		expect(playback.positionOf("b")).toBe(5000);
	});

	it("seeks before the start to the start", async () => {
		await playing({ key: "a" });
		playback.seek({ key: "a", positionMs: -500 });

		expect(audio.currentTime).toBe(0);
		expect(playback.positionOf("a")).toBe(0);
	});
});

describe("ending", () => {
	it("returns to rest at the start when the voice message ends", async () => {
		await playing({ key: "a" });
		audio.currentTime = 7.4;
		runFrame();
		audio.fire("ended");

		expect(playback.statusOf("a")).toBe("rest");
		expect(playback.positionOf("a")).toBe(0);
		expect(playback.playing).toBe(false);
		expect(frames.size).toBe(0);
	});

	it("returns to rest when the element pauses right before it ends", async () => {
		await playing({ key: "a" });
		audio.currentTime = 7.4;
		audio.fire("pause");
		audio.fire("ended");

		expect(playback.statusOf("a")).toBe("rest");
		expect(playback.positionOf("a")).toBe(0);
	});

	it("plays again from the start without loading again", async () => {
		const source = await playing({ key: "a" });
		audio.currentTime = 7.4;
		audio.fire("ended");
		await playback.play({ key: "a", source });

		expect(source).toHaveBeenCalledOnce();
		expect(audio.currentTime).toBe(0);
		expect(playback.statusOf("a")).toBe("playing");
	});
});

describe("failing", () => {
	it("reports a source that fails once and returns to rest", async () => {
		const error = new Error("offline");
		await playback.play({
			key: "a",
			source: vi.fn<VoiceSource>(() => Promise.reject(error)),
		});

		expect(onFailure.mock.calls).toEqual([[error]]);
		expect(playback.statusOf("a")).toBe("rest");
		expect(audio.play).not.toHaveBeenCalled();
	});

	it("loads the source again after it failed", async () => {
		const source = vi
			.fn<VoiceSource>()
			.mockRejectedValueOnce(new Error("offline"))
			.mockResolvedValueOnce("blob:a");
		await playback.play({ key: "a", source });
		await playback.play({ key: "a", source });

		expect(source).toHaveBeenCalledTimes(2);
		expect(audio.src).toBe("blob:a");
		expect(playback.statusOf("a")).toBe("playing");
	});

	it("reports an element that refuses to play once and returns to rest", async () => {
		const refusal = new DOMException("Not allowed", "NotAllowedError");
		audio.play.mockRejectedValueOnce(refusal);
		await playing({ key: "a" });

		expect(onFailure.mock.calls).toEqual([[refusal]]);
		expect(playback.statusOf("a")).toBe("rest");
		expect(frames.size).toBe(0);
	});

	it("tries the element again on the next play after it refused", async () => {
		audio.play.mockRejectedValueOnce(
			new DOMException("No", "NotAllowedError"),
		);
		const source = await playing({ key: "a" });
		await playback.play({ key: "a", source });

		expect(audio.play).toHaveBeenCalledTimes(2);
		expect(playback.statusOf("a")).toBe("playing");
	});

	it("stops and reports an element error with what the element said", async () => {
		await playing({ key: "a" });
		const error = { code: 4, message: "DEMUXER_ERROR" } as MediaError;
		Object.assign(audio, { currentTime: 2.5, error });
		audio.fire("error");

		expect(playback.statusOf("a")).toBe("rest");
		expect(audio.pause).toHaveBeenCalledOnce();
		expect(onFailure).toHaveBeenCalledOnce();
		const reported = onFailure.mock.calls[0]?.[0] as Error;
		expect(reported).toBeInstanceOf(Error);
		expect(reported.message).toContain(
			describeMediaError({ error, elapsedSeconds: 2.5 }),
		);
		expect(frames.size).toBe(0);
	});

	it("loads the source again after an element error", async () => {
		const source = await playing({ key: "a" });
		audio.fire("error");
		audio.src = "";
		await playback.play({ key: "a", source });

		expect(source).toHaveBeenCalledTimes(2);
		expect(audio.src).toBe("blob:a");
		expect(playback.statusOf("a")).toBe("playing");
	});

	it("reports an element error once when the start is rejected after it", async () => {
		const started = Promise.withResolvers<void>();
		audio.play.mockReturnValueOnce(started.promise);
		void playback.play({ key: "a", source: sourceOf("blob:a") });
		await settle();

		audio.fire("error");
		started.reject(new DOMException("Unsupported", "NotSupportedError"));
		await settle();

		expect(onFailure).toHaveBeenCalledOnce();
		expect(playback.statusOf("a")).toBe("rest");
	});

	it("ignores an element error at rest", async () => {
		await playing({ key: "a" });
		playback.stop();
		audio.fire("error");

		expect(onFailure).not.toHaveBeenCalled();
	});

	it("does nothing with a load that finishes after a stop", async () => {
		const { loaded, source } = pendingSource();
		void playback.play({ key: "a", source });
		playback.stop();

		loaded.resolve("blob:a");
		await settle();

		expect(audio.play).not.toHaveBeenCalled();
		expect(playback.statusOf("a")).toBe("rest");
		expect(onFailure).not.toHaveBeenCalled();
	});

	it("does not report a load that fails after a stop", async () => {
		const { loaded, source } = pendingSource();
		void playback.play({ key: "a", source });
		playback.stop();

		loaded.reject(new Error("offline"));
		await settle();

		expect(onFailure).not.toHaveBeenCalled();
		expect(playback.statusOf("a")).toBe("rest");
	});

	it("does not report a load that fails after another voice message started", async () => {
		const { loaded, source } = pendingSource();
		void playback.play({ key: "a", source });
		await playing({ key: "b" });

		loaded.reject(new Error("offline"));
		await settle();

		expect(onFailure).not.toHaveBeenCalled();
		expect(statuses("a", "b")).toEqual(["rest", "playing"]);
	});
});

describe("mounting", () => {
	it("stops when the last copy of the playing voice message goes away", async () => {
		const unmountFirst = playback.mount("a");
		const unmountSecond = playback.mount("a");
		await playing({ key: "a" });

		unmountFirst();
		expect(playback.statusOf("a")).toBe("playing");

		unmountSecond();
		expect(playback.statusOf("a")).toBe("rest");
		expect(audio.pause).toHaveBeenCalledOnce();
	});

	it("keeps playing when another voice message goes away", async () => {
		playback.mount("a");
		const unmountOther = playback.mount("b");
		await playing({ key: "a" });

		unmountOther();
		expect(playback.statusOf("a")).toBe("playing");
	});

	it("returns a paused voice message to rest when it goes away", async () => {
		const unmount = playback.mount("a");
		await playing({ key: "a" });
		audio.currentTime = 2;
		playback.pause();

		unmount();
		expect(playback.statusOf("a")).toBe("rest");
		expect(playback.positionOf("a")).toBe(0);
	});

	it("counts the copies of a voice message mounted again from scratch", async () => {
		playback.mount("a")();
		const unmount = playback.mount("a");
		await playing({ key: "a" });

		unmount();
		expect(playback.statusOf("a")).toBe("rest");
	});

	it("cancels a load when the voice message goes away", async () => {
		const unmount = playback.mount("a");
		const { loaded, source } = pendingSource();
		void playback.play({ key: "a", source });

		unmount();
		loaded.resolve("blob:a");
		await settle();

		expect(playback.statusOf("a")).toBe("rest");
		expect(audio.play).not.toHaveBeenCalled();
	});
});

describe("forgetting", () => {
	it("stops and empties the element", async () => {
		await playing({ key: "a" });
		playback.forget();

		expect(playback.statusOf("a")).toBe("rest");
		expect(audio.pause).toHaveBeenCalledOnce();
		expect(audio.removeAttribute).toHaveBeenCalledWith("src");
		expect(audio.load).toHaveBeenCalledOnce();
		expect(audio.src).toBe("");
	});

	it("loads the source again after it forgot", async () => {
		const source = await playing({ key: "a" });
		playback.forget();
		await playback.play({ key: "a", source });

		expect(source).toHaveBeenCalledTimes(2);
		expect(audio.src).toBe("blob:a");
		expect(playback.statusOf("a")).toBe("playing");
	});

	it("needs no element to forget", () => {
		playback.forget();
		expect(createAudio).not.toHaveBeenCalled();
	});
});

describe("reactivity", () => {
	it("tells effects about every status of a voice message", async () => {
		const seen: VoiceStatus[] = [];
		const stop = $effect.root(() => {
			$effect(() => {
				seen.push(playback.statusOf("a"));
			});
		});
		flushSync();

		const { loaded, source } = pendingSource();
		void playback.play({ key: "a", source });
		flushSync();
		loaded.resolve("blob:a");
		await settle();
		flushSync();
		playback.pause();
		flushSync();
		playback.stop();
		flushSync();
		stop();

		expect(seen).toEqual(["rest", "loading", "playing", "paused", "rest"]);
	});

	it("tells effects about the position as it follows the element", async () => {
		const seen: number[] = [];
		await playing({ key: "a" });
		const stop = $effect.root(() => {
			$effect(() => {
				seen.push(playback.positionOf("a"));
			});
		});
		flushSync();

		audio.currentTime = 0.5;
		runFrame();
		flushSync();
		audio.currentTime = 1;
		runFrame();
		flushSync();
		stop();

		expect(seen).toEqual([0, 500, 1000]);
	});
});

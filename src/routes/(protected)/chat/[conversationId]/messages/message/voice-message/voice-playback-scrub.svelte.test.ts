import { beforeEach, describe, expect, it, type Mock, vi } from "vitest";

import {
	type AudioLike,
	VoicePlayback,
	type VoiceSource,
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
	readonly removeAttribute = vi.fn();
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
let onFailure: Mock<(error: unknown) => void>;
let frames: Map<number, () => void>;
let playback: VoicePlayback;

const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

function runFrame(): void {
	const due = [...frames.values()];
	frames.clear();
	for (const run of due) run();
}

function pendingSource() {
	const loaded = Promise.withResolvers<string>();
	return { loaded, source: vi.fn<VoiceSource>(() => loaded.promise) };
}

async function playing({ key }: { key: string }) {
	await playback.play({ key, source: () => Promise.resolve(`blob:${key}`) });
}

beforeEach(() => {
	audio = new FakeAudio();
	onFailure = vi.fn();
	frames = new Map();
	let lastFrame = 0;
	playback = new VoicePlayback({
		createAudio: () => audio as unknown as AudioLike,
		requestFrame: (run) => {
			lastFrame++;
			frames.set(lastFrame, run);
			return lastFrame;
		},
		cancelFrame: (frame) => frames.delete(frame),
		onFailure,
	});
});

describe("scrubbing", () => {
	it("silences a playing message while held and plays on from the new spot once let go", async () => {
		await playing({ key: "a" });
		audio.currentTime = 2;

		playback.beginScrub("a");
		audio.fire("pause");
		playback.seek({ key: "a", positionMs: 5000 });
		playback.seek({ key: "a", positionMs: 7000 });

		expect(audio.paused).toBe(true);
		expect(audio.play).toHaveBeenCalledOnce();
		expect(playback.statusOf("a")).toBe("playing");
		expect(playback.positionOf("a")).toBe(7000);
		runFrame();
		expect(playback.positionOf("a")).toBe(7000);

		playback.endScrub("a");
		await settle();

		expect(audio.play).toHaveBeenCalledTimes(2);
		expect(audio.currentTime).toBe(7);
		expect(playback.statusOf("a")).toBe("playing");
		audio.currentTime = 7.5;
		runFrame();
		expect(playback.positionOf("a")).toBe(7500);
	});

	it("leaves a paused message paused once let go", async () => {
		await playing({ key: "a" });
		playback.pause();

		playback.beginScrub("a");
		playback.seek({ key: "a", positionMs: 3000 });
		playback.endScrub("a");
		await settle();

		expect(audio.play).toHaveBeenCalledOnce();
		expect(playback.statusOf("a")).toBe("paused");
		expect(playback.positionOf("a")).toBe(3000);
	});

	it("stays paused when something pauses it while held", async () => {
		await playing({ key: "a" });

		playback.beginScrub("a");
		playback.pause();
		playback.endScrub("a");
		await settle();

		expect(audio.play).toHaveBeenCalledOnce();
		expect(playback.statusOf("a")).toBe("paused");
	});

	it("holds a message that finishes loading while held until it is let go", async () => {
		const { loaded, source } = pendingSource();
		void playback.play({ key: "a", source });

		playback.beginScrub("a");
		playback.seek({ key: "a", positionMs: 4000 });
		loaded.resolve("blob:a");
		await settle();

		expect(audio.src).toBe("blob:a");
		expect(audio.play).not.toHaveBeenCalled();
		expect(playback.statusOf("a")).toBe("playing");

		playback.endScrub("a");
		await settle();

		expect(audio.currentTime).toBe(4);
		expect(audio.play).toHaveBeenCalledOnce();
	});

	it("never holds a message that is not the current one", async () => {
		await playing({ key: "a" });

		playback.beginScrub("b");
		playback.endScrub("b");

		expect(audio.pause).not.toHaveBeenCalled();
		expect(playback.statusOf("a")).toBe("playing");
	});

	it("reports a message that cannot play on once let go", async () => {
		await playing({ key: "a" });
		playback.beginScrub("a");
		audio.play.mockRejectedValueOnce(new Error("decoder gone"));

		playback.endScrub("a");
		await settle();

		expect(onFailure).toHaveBeenCalledOnce();
		expect(playback.statusOf("a")).toBe("rest");
	});

	it("forgets a scrub that ends with the message stopping, so the next one plays", async () => {
		await playing({ key: "a" });
		playback.beginScrub("a");
		playback.stop();

		await playing({ key: "b" });

		expect(audio.src).toBe("blob:b");
		expect(audio.play).toHaveBeenCalledTimes(2);
		expect(playback.statusOf("b")).toBe("playing");
	});
});

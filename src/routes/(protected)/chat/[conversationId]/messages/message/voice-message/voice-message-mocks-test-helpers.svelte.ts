import { vi } from "vitest";

import { VoicePlayback } from "./voice-playback.svelte";

class FakeAudio extends EventTarget {
	src = "";
	currentTime = 0;
	error: MediaError | null = null;
	paused = true;
	play = vi.fn(() => {
		this.paused = false;
		return Promise.resolve();
	});
	pause = vi.fn(() => {
		this.paused = true;
	});
	load = vi.fn();
	removeAttribute = vi.fn();
}

let lastFrame = 0;

export const frames: { frame: number; run: () => void }[] = [];
export const audio = new FakeAudio();
export const recording = $state({ phase: "idle" });
export const direction: { current: "ltr" | "rtl" } = { current: "ltr" };
export const loadVoice = vi.fn();
export const renew = vi.fn(() => Promise.resolve());

export const player = {
	voicePlayback: new VoicePlayback({
		createAudio: () => audio,
		requestFrame: (run) => {
			lastFrame += 1;
			frames.push({ frame: lastFrame, run });
			return lastFrame;
		},
		cancelFrame: (frame) => {
			const index = frames.findIndex((due) => due.frame === frame);
			if (index !== -1) frames.splice(index, 1);
		},
		onFailure: vi.fn(),
	}),
};
export const renewal = { mediaRenewal: () => renew };
export const keeper = {
	hasVoiceRecordingKeeper: () => true,
	getVoiceRecordingKeeper: () => ({ recording }),
};
export const textDirection = () => direction.current;

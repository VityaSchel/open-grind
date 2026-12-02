import { describeMediaError } from "#lib/platform/media-failure.ts";

export type VoiceStatus = "rest" | "loading" | "playing" | "paused";

type Current = {
	key: string;
	status: Exclude<VoiceStatus, "rest">;
	positionMs: number;
};

export type VoiceSource = () => Promise<string>;

export type AudioLike = Pick<
	HTMLAudioElement,
	| "src"
	| "currentTime"
	| "error"
	| "paused"
	| "play"
	| "pause"
	| "load"
	| "removeAttribute"
	| "addEventListener"
>;

export class VoicePlayback {
	#current = $state.raw<Current | null>(null);
	#audio: AudioLike | null = null;
	#loadedKey: string | null = null;
	#generation = 0;
	#frame = 0;
	#mounted: Partial<Record<string, number>> = {};
	#scrubbing = false;
	readonly #createAudio: () => AudioLike;
	readonly #requestFrame: (run: () => void) => number;
	readonly #cancelFrame: (frame: number) => void;
	readonly #onFailure: (error: unknown) => void;

	constructor({
		createAudio = () => new Audio(),
		requestFrame = (run) => requestAnimationFrame(run),
		cancelFrame = (frame) => cancelAnimationFrame(frame),
		onFailure,
	}: {
		createAudio?: () => AudioLike;
		requestFrame?: (run: () => void) => number;
		cancelFrame?: (frame: number) => void;
		onFailure: (error: unknown) => void;
	}) {
		this.#createAudio = createAudio;
		this.#requestFrame = requestFrame;
		this.#cancelFrame = cancelFrame;
		this.#onFailure = onFailure;
	}

	statusOf(key: string): VoiceStatus {
		return this.#current?.key === key ? this.#current.status : "rest";
	}

	positionOf(key: string): number {
		return this.#current?.key === key ? this.#current.positionMs : 0;
	}

	get playing(): boolean {
		return this.#current?.status === "playing";
	}

	async play({ key, source }: { key: string; source: VoiceSource }) {
		const current = this.#current;
		if (current?.key === key && current.status !== "paused") return;
		const positionMs = current?.key === key ? current.positionMs : 0;
		if (current !== null && current.key !== key) this.stop();
		const generation = ++this.#generation;
		this.#current = { key, status: "loading", positionMs };
		try {
			const audio = this.#element();
			if (this.#loadedKey !== key) {
				const src = await source();
				if (generation !== this.#generation) return;
				audio.src = src;
				this.#loadedKey = key;
			}
			if (this.#scrubbing) {
				this.#current = {
					key,
					status: "playing",
					positionMs: this.positionOf(key),
				};
				return;
			}
			await this.#start({ audio, key, generation });
		} catch (error) {
			if (generation !== this.#generation) return;
			this.stop();
			this.#onFailure(error);
		}
	}

	beginScrub(key: string): void {
		const current = this.#current;
		if (current?.key !== key) return;
		this.#scrubbing = true;
		if (current.status !== "playing") return;
		this.#generation++;
		this.#cancelFrame(this.#frame);
		this.#audio?.pause();
	}

	endScrub(key: string): void {
		if (!this.#scrubbing) return;
		this.#scrubbing = false;
		const current = this.#current;
		const audio = this.#audio;
		if (current?.key !== key || current.status !== "playing") return;
		if (audio === null || this.#loadedKey !== key) return;
		const generation = ++this.#generation;
		this.#start({ audio, key, generation }).catch((error: unknown) => {
			if (generation !== this.#generation) return;
			this.stop();
			this.#onFailure(error);
		});
	}

	pause(): void {
		const current = this.#current;
		if (current === null || current.status === "paused") return;
		this.#generation++;
		this.#cancelFrame(this.#frame);
		const positionMs =
			current.status === "playing" && this.#audio !== null
				? this.#audio.currentTime * 1000
				: current.positionMs;
		this.#audio?.pause();
		this.#current = { ...current, status: "paused", positionMs };
	}

	seek({ key, positionMs }: { key: string; positionMs: number }): void {
		const current = this.#current;
		const at = Math.max(positionMs, 0);
		if (current?.key !== key) {
			if (current !== null) this.stop();
			this.#current = { key, status: "paused", positionMs: at };
			return;
		}
		if (this.#loadedKey === key && this.#audio !== null)
			this.#audio.currentTime = at / 1000;
		this.#current = { ...current, positionMs: at };
	}

	stop(): void {
		this.#scrubbing = false;
		this.#generation++;
		this.#cancelFrame(this.#frame);
		this.#audio?.pause();
		this.#current = null;
	}

	mount(key: string): () => void {
		this.#mounted[key] = (this.#mounted[key] ?? 0) + 1;
		return () => {
			const left = (this.#mounted[key] ?? 1) - 1;
			if (left > 0) {
				this.#mounted[key] = left;
				return;
			}
			delete this.#mounted[key];
			if (this.#current?.key === key) this.stop();
		};
	}

	forget(): void {
		this.stop();
		this.#audio?.removeAttribute("src");
		this.#audio?.load();
		this.#loadedKey = null;
	}

	#element(): AudioLike {
		if (this.#audio !== null) return this.#audio;
		const audio = this.#createAudio();
		audio.addEventListener("ended", () => this.stop());
		audio.addEventListener("pause", () => {
			if (this.#scrubbing) return;
			if (this.#current?.status === "playing") this.pause();
		});
		audio.addEventListener("error", () => {
			if (this.#current === null) return;
			const detail = describeMediaError({
				error: audio.error,
				elapsedSeconds: audio.currentTime,
			});
			this.#loadedKey = null;
			this.stop();
			this.#onFailure(
				new Error(`The voice message could not be played: ${detail}`),
			);
		});
		this.#audio = audio;
		return audio;
	}

	async #start({
		audio,
		key,
		generation,
	}: {
		audio: AudioLike;
		key: string;
		generation: number;
	}): Promise<void> {
		audio.currentTime = this.positionOf(key) / 1000;
		await audio.play();
		if (generation !== this.#generation) return;
		this.#current = {
			key,
			status: "playing",
			positionMs: this.positionOf(key),
		};
		this.#follow(generation);
	}

	#follow(generation: number): void {
		const step = () => {
			const current = this.#current;
			if (generation !== this.#generation || current === null) return;
			if (this.#audio !== null)
				this.#current = {
					...current,
					positionMs: this.#audio.currentTime * 1000,
				};
			this.#frame = this.#requestFrame(step);
		};
		this.#frame = this.#requestFrame(step);
	}
}

import { tick } from "svelte";

import { onSignOut } from "#lib/api/sign-out.ts";
import { playHaptic } from "#lib/haptics.ts";
import {
	cancelVoice,
	type VoiceEnd,
	type VoiceEvent,
	type VoiceRefusal,
	type VoiceStanding,
	type VoiceStart,
} from "#lib/platform/voice-recorder.ts";
import {
	type VoiceMessageToasts,
	voiceMessageToasts,
	type VoiceProblem,
} from "./voice-message-toasts";
import {
	nativeBridge,
	type Schedule,
	scheduleTimeout,
	type VoiceBridge,
} from "./voice-recording-bridge";
import {
	abandonDeliveries,
	type SendMessages,
	VoiceDelivery,
} from "./voice-recording-delivery";
import {
	endProblems,
	NativeEnd,
	refusalProblems,
} from "./voice-recording-problems";

export const MIN_VOICE_MS = 500;
export const MAX_VOICE_MS = 65_000;
export const PRESS_PAUSE_MS = 350;
export const PING_PATIENCE_MS = 6000;
export const FULL_LOUDNESS_RMS = 3600;
const STOPWATCH_STEP_MS = 50;

type VoicePhase = "idle" | "starting" | "holding" | "locked";

export type VoiceMode = "hold" | "locked";

type Session = {
	readonly attempt: string;
	readonly conversationId: string;
	readonly end: NativeEnd;
	mode: VoiceMode;
	stage: "starting" | "showing" | "sent" | "dropped";
	shownAt: number;
	beganAt: number | null;
};

let cancelLatestRecording = () => {};

onSignOut(() => {
	cancelLatestRecording();
	abandonDeliveries();
	void cancelVoice(null).catch(console.error);
	return Promise.resolve();
});

export class VoiceRecording {
	phase = $state<VoicePhase>("idle");
	full = $state(false);
	elapsedMs = $state(0);
	ending = $state<"sent" | "discarded" | null>(null);

	readonly #bridge: VoiceBridge;
	readonly #sendMessages: SendMessages;
	readonly #conversationId: () => string;
	readonly #toasts: VoiceMessageToasts;
	readonly #haptic: () => void;
	readonly #now: () => number;
	readonly #schedule: Schedule;
	#session: Session | null = null;
	#loudness = 0;
	#destroyed = false;
	#leftAt = Number.NEGATIVE_INFINITY;
	#stopStopwatch = () => {};
	#stopExpectingPing = () => {};
	#stopWatchingPage = () => {};

	constructor({
		bridge = nativeBridge,
		sendMessages,
		conversationId = () => "",
		toasts = voiceMessageToasts,
		haptic = () => playHaptic("tap"),
		now = () => performance.now(),
		schedule = scheduleTimeout,
	}: {
		bridge?: VoiceBridge;
		sendMessages: SendMessages;
		conversationId?: () => string;
		toasts?: VoiceMessageToasts;
		haptic?: () => void;
		now?: () => number;
		schedule?: Schedule;
	}) {
		this.#bridge = bridge;
		this.#sendMessages = sendMessages;
		this.#conversationId = conversationId;
		this.#toasts = toasts;
		this.#haptic = haptic;
		this.#now = now;
		this.#schedule = schedule;
	}

	get showing(): boolean {
		return this.phase === "holding" || this.phase === "locked";
	}

	get conversationId(): string | null {
		return this.#session?.conversationId ?? null;
	}

	get loudness(): number {
		return this.#loudness;
	}

	get acceptsPress(): boolean {
		return !this.showing && this.#now() - this.#leftAt >= PRESS_PAUSE_MS;
	}

	async start({ mode }: { mode: VoiceMode }): Promise<void> {
		if (this.#destroyed) return;
		if (this.#session !== null) {
			if (this.#session.stage === "starting") this.cancel();
			return;
		}
		cancelLatestRecording();
		cancelLatestRecording = () => this.cancel();
		const session: Session = {
			attempt: crypto.randomUUID(),
			conversationId: this.#conversationId(),
			end: new NativeEnd(),
			mode,
			stage: "starting",
			shownAt: 0,
			beganAt: null,
		};
		this.#session = session;
		this.ending = null;
		this.elapsedMs = 0;
		this.phase = "starting";
		const answer = await this.#open(session);
		if (answer.kind === "refused") {
			this.#refused({ session, reason: answer.reason });
			return;
		}
		if (this.#session !== session) {
			this.#discard(session);
			return;
		}
		session.stage = "showing";
		session.shownAt = this.#now();
		this.phase = session.mode === "hold" ? "holding" : "locked";
		this.#haptic();
		this.#expectPing(session);
		this.#watchPage(session);
		await this.#begin(session);
	}

	lock(): void {
		const session = this.#session;
		if (session?.mode !== "hold") return;
		session.mode = "locked";
		if (session.stage !== "showing") return;
		this.phase = "locked";
		this.#haptic();
	}

	release(): void {
		const session = this.#session;
		if (session?.mode !== "hold") return;
		if (session.stage === "showing") this.send();
		else this.cancel();
	}

	send(): void {
		const session = this.#session;
		if (session?.stage !== "showing") return;
		if (session.conversationId !== this.#conversationId()) {
			this.interrupt();
			return;
		}
		const { attempt, end, shownAt, beganAt } = session;
		const now = this.#now();
		if (now - shownAt < MIN_VOICE_MS) {
			this.cancel();
			return;
		}
		const delivery = new VoiceDelivery({
			attempt,
			end,
			bridge: this.#bridge,
			toasts: this.#toasts,
			schedule: this.#schedule,
		});
		delivery.stopCapture();
		this.#session = null;
		session.stage = "sent";
		this.#leave("sent");
		this.#haptic();
		void delivery.handOver({
			sendMessages: this.#sendMessages,
			durationMs: Math.min(now - (beganAt ?? shownAt), MAX_VOICE_MS),
		});
	}

	cancel(): void {
		const session = this.#session;
		if (session === null) return;
		this.#discard(session);
		this.#drop(session);
	}

	dismiss(): void {
		const { showing } = this;
		this.cancel();
		if (showing) this.#haptic();
	}

	interrupt(): void {
		const { showing } = this;
		this.cancel();
		if (showing) this.#toasts.showProblem("interrupted");
	}

	exitFinished(): void {
		this.ending = null;
		if (this.#session === null) this.elapsedMs = 0;
	}

	destroy(): void {
		this.#destroyed = true;
		this.cancel();
	}

	async #open(session: Session): Promise<VoiceStart> {
		try {
			return await this.#bridge.startVoice({
				attempt: session.attempt,
				onEvent: (event) => this.#receive({ session, event }),
			});
		} catch (error) {
			console.error("Failed to start a voice recording", error);
			return { kind: "refused", reason: "failed" };
		}
	}

	async #begin(session: Session): Promise<void> {
		await tick();
		if (session.stage !== "showing") return;
		const begun = await this.#bridge
			.beginVoice(session.attempt)
			.catch((error: unknown) => {
				console.error("Failed to begin a voice recording", error);
				return false;
			});
		if (session.stage !== "showing") return;
		if (!begun) await this.#lose(session);
		else if (!this.full) this.#runStopwatch(session);
	}

	#runStopwatch(session: Session): void {
		const beganAt = this.#now();
		session.beganAt = beganAt;
		const step = () => {
			this.elapsedMs = Math.min(this.#now() - beganAt, MAX_VOICE_MS);
			this.#stopStopwatch = this.#schedule({
				run: step,
				ms: STOPWATCH_STEP_MS,
			});
		};
		step();
	}

	#expectPing(session: Session): void {
		this.#stopExpectingPing();
		if (this.full) return;
		this.#stopExpectingPing = this.#schedule({
			run: () => {
				this.#expectPing(session);
				void this.#checkAlive(session);
			},
			ms: PING_PATIENCE_MS,
		});
	}

	#watchPage(session: Session): void {
		const watching = new AbortController();
		this.#stopWatchingPage = () => watching.abort();
		document.addEventListener(
			"visibilitychange",
			() => {
				if (document.visibilityState === "visible")
					void this.#checkAlive(session);
			},
			{ signal: watching.signal },
		);
	}

	#receive({ session, event }: { session: Session; event: VoiceEvent }) {
		switch (event.type) {
			case "ping":
				void this.#answerPing(session);
				return;
			case "level":
				if (session.stage === "showing" && !this.full)
					this.#loudness = Math.min(event.rms / FULL_LOUDNESS_RMS, 1);
				return;
			case "limit":
				this.#fill(session);
				return;
			case "ended":
				this.#ended({ session, reason: event.reason });
		}
	}

	async #answerPing(session: Session): Promise<void> {
		switch (session.stage) {
			case "starting":
			case "sent":
				return;
			case "showing":
				this.#expectPing(session);
				await this.#checkAlive(session);
				return;
			case "dropped":
				await this.#pong({ session, showing: false });
		}
	}

	async #checkAlive(session: Session): Promise<void> {
		const standing = await this.#pong({ session, showing: true });
		if (session.stage !== "showing") return;
		switch (standing) {
			case "recording":
				return;
			case "full":
				this.#fill(session);
				return;
			case "over":
				await this.#lose(session);
		}
	}

	#fill(session: Session): void {
		if (session.stage !== "showing" || this.full) return;
		this.#stopStopwatch();
		this.#stopExpectingPing();
		this.#loudness = 0;
		this.elapsedMs = MAX_VOICE_MS;
		this.full = true;
		this.lock();
	}

	async #pong({
		session: { attempt },
		showing,
	}: {
		session: Session;
		showing: boolean;
	}): Promise<VoiceStanding> {
		try {
			return await this.#bridge.answerVoicePing({ attempt, showing });
		} catch (error) {
			console.error("Failed to answer the voice recorder", error);
			return "over";
		}
	}

	#refused({ session, reason }: { session: Session; reason: VoiceRefusal }) {
		if (this.#session === session) this.#drop(session);
		if (reason === "failed") this.#discard(session);
		if (!session.end.heard) this.#report(refusalProblems[reason]);
	}

	#ended({ session, reason }: { session: Session; reason: VoiceEnd }) {
		session.end.hear(reason);
		if (this.#session !== session) return;
		this.#drop(session);
		this.#report(endProblems[reason]);
	}

	async #lose(session: Session): Promise<void> {
		this.cancel();
		const problem = await session.end.problem(this.#schedule);
		if (problem !== null) this.#toasts.showProblem(problem);
	}

	#drop(session: Session): void {
		const shown = session.stage === "showing";
		this.#session = null;
		session.stage = "dropped";
		if (shown) this.#leave("discarded");
		else this.phase = "idle";
	}

	#leave(ending: "sent" | "discarded"): void {
		this.#loudness = 0;
		this.full = false;
		this.#stopStopwatch();
		this.#stopExpectingPing();
		this.#stopWatchingPage();
		this.#leftAt = this.#now();
		this.phase = "idle";
		this.ending = ending;
	}

	#discard({ attempt }: Session): void {
		this.#bridge.cancelVoice(attempt).catch((error: unknown) => {
			console.error("Failed to discard a voice recording", error);
		});
	}

	#report(problem: VoiceProblem | null): void {
		if (problem === null || this.#destroyed) return;
		this.#toasts.showProblem(problem);
	}
}

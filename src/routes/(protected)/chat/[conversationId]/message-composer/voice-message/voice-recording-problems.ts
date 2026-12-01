import type { VoiceEnd, VoiceRefusal } from "#lib/platform/voice-recorder.ts";
import type { VoiceProblem } from "./voice-message-toasts";
import type { Schedule } from "./voice-recording-bridge";

export const END_PATIENCE_MS = 300;

export const refusalProblems: Record<VoiceRefusal, VoiceProblem | null> = {
	permissionGranted: null,
	permissionDeclined: null,
	permissionBlocked: "permissionBlocked",
	noMicrophone: "noMicrophone",
	muted: "muted",
	busy: "busy",
	hidden: null,
	canceled: null,
	signedOut: null,
	failed: "startFailed",
};

export const endProblems: Record<VoiceEnd, VoiceProblem | null> = {
	deviceLost: "deviceLost",
	interrupted: "interrupted",
	silenced: "silenced",
	hidden: "hidden",
	signedOut: null,
	unresponsive: "failed",
	closed: null,
	failed: "failed",
};

export class NativeEnd {
	#reason: VoiceEnd | null = null;
	#onHeard = () => {};

	get heard(): boolean {
		return this.#reason !== null;
	}

	hear(reason: VoiceEnd): void {
		this.#reason ??= reason;
		this.#onHeard();
	}

	async problem(schedule: Schedule): Promise<VoiceProblem | null> {
		if (!this.heard) {
			await new Promise<void>((resolve) => {
				const stopWaiting = schedule({
					run: resolve,
					ms: END_PATIENCE_MS,
				});
				this.#onHeard = () => {
					stopWaiting();
					resolve();
				};
			});
		}
		return endProblems[this.#reason ?? "failed"];
	}
}

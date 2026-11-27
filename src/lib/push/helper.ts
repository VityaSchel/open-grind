import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import z from "zod";

const STATE_EVENT = "push-helper-state";
const STOPPED_EVENT = "push-helper-stopped";

const helperStateSchema = z.enum([
	"notApplicable",
	"unavailable",
	"notInstalled",
	"off",
	"pairing",
	"paired",
	"pairAgain",
	"stopped",
]);

export type HelperState = z.infer<typeof helperStateSchema>;

const helperStatePayloadSchema = z.object({ state: helperStateSchema });

async function answeredState(command: string): Promise<HelperState> {
	return helperStatePayloadSchema.parse(await invoke(command)).state;
}

export function helperState(): Promise<HelperState> {
	return answeredState("push_helper_state");
}

export function turnOnHelper(): Promise<HelperState> {
	return answeredState("push_helper_turn_on");
}

export function cancelHelperPairing(): Promise<HelperState> {
	return answeredState("push_helper_cancel");
}

export function turnOffHelper(): Promise<HelperState> {
	return answeredState("push_helper_turn_off");
}

export function followHelperState(
	handler: (state: HelperState) => void,
): () => void {
	const unlisten = listen<unknown>(STATE_EVENT, ({ payload }) => {
		const parsed = helperStatePayloadSchema.safeParse(payload);
		if (parsed.success) handler(parsed.data.state);
	});
	return () => void unlisten.then((stop) => stop());
}

export function followHelperStops(handler: () => void): () => void {
	const unlisten = listen(STOPPED_EVENT, () => handler());
	return () => void unlisten.then((stop) => stop());
}

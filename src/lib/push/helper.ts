import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import z from "zod";

const STATE_EVENT = "push-helper-state";

const HELPER_NOTICES = ["stopped", "outdated", "damaged", "missing"] as const;

export type HelperNotice = (typeof HELPER_NOTICES)[number];

const NOTICE_EVENTS = {
	stopped: "push-helper-stopped",
	outdated: "push-helper-outdated",
	damaged: "push-helper-damaged",
	missing: "push-helper-missing",
} as const satisfies Record<HelperNotice, string>;

const helperStateSchema = z.enum([
	"notApplicable",
	"unavailable",
	"notInstalled",
	"off",
	"pairing",
	"paired",
	"pairAgain",
	"missing",
	"stopped",
	"outdated",
	"damaged",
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

export function followHelperNotices(
	handler: (notice: HelperNotice) => void,
): () => void {
	const unlistens = HELPER_NOTICES.map((notice) =>
		listen(NOTICE_EVENTS[notice], () => handler(notice)),
	);
	return () => {
		for (const unlisten of unlistens) void unlisten.then((stop) => stop());
	};
}

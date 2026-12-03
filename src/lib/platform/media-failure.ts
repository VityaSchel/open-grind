import { invoke } from "@tauri-apps/api/core";
import z from "zod";

const mediaFailureSchema = z.object({
	kind: z.enum([
		"status",
		"connect",
		"transport",
		"timeout",
		"tooLarge",
		"refused",
		"notReady",
	]),
	status: z.int().nullable(),
	phase: z
		.enum(["sending", "headers", "receiving", "unfinished", "other"])
		.nullable(),
	host: z.string(),
	signatureExpired: z.boolean(),
});

export type MediaFailure = z.infer<typeof mediaFailureSchema>;

export type MediaRemedy = "retry" | "renew" | "none";

export function asMediaFailure(value: unknown): MediaFailure | null {
	const failure = mediaFailureSchema.safeParse(value);
	return failure.success ? failure.data : null;
}

export async function mediaFailure(src: string): Promise<MediaFailure | null> {
	try {
		return mediaFailureSchema
			.nullable()
			.parse(await invoke("media_failure", { src }));
	} catch (error) {
		console.error(error);
		return null;
	}
}

export function remedyFor(failure: MediaFailure | null): MediaRemedy {
	if (failure === null) return "none";
	if (failure.status === 403) return "renew";
	const transient =
		failure.kind === "connect" ||
		failure.kind === "transport" ||
		failure.kind === "notReady" ||
		(failure.kind === "timeout" && failure.phase !== "unfinished") ||
		(failure.status ?? 0) >= 500;
	if (transient) return "retry";
	return failure.signatureExpired ? "renew" : "none";
}

export function describeMediaFailure(failure: MediaFailure | null): string {
	if (failure === null) return "no details";
	const what =
		failure.kind === "status"
			? `status ${failure.status}`
			: failure.phase === null
				? failure.kind
				: `${failure.kind} (${failure.phase})`;
	const expired = failure.signatureExpired ? ", signature expired" : "";
	return `${what} from ${failure.host}${expired}`;
}

export function describeMediaError({
	error,
	elapsedSeconds,
}: {
	error: Pick<MediaError, "code" | "message"> | null;
	elapsedSeconds: number;
}): string {
	const after = `after ${elapsedSeconds.toFixed(1)}s`;
	if (error === null) return `unknown media error ${after}`;
	const message = error.message === "" ? "" : `: ${error.message}`;
	return `MediaError ${error.code} ${after}${message}`;
}

import { t } from "#lib/i18n/index.ts";
import type { GoogleSignInMode } from "#lib/api/google-handoff-state.svelte.ts";
import type { UpdateStage } from "#lib/updates/stage.ts";

export type GoogleSignInView = "install" | "continue" | "paste";

export function googleSignInView({
	mode,
	pasting,
	installed,
}: {
	mode: GoogleSignInMode;
	pasting: boolean;
	installed: boolean;
}): GoogleSignInView {
	if (pasting) return "paste";
	switch (mode) {
		case "companion":
			return installed ? "continue" : "install";
		case "window":
			return "continue";
		case "paste":
			return "paste";
	}
}

export function stageAwaitsUser(stage: UpdateStage | null): boolean {
	return stage === "available" || stage === "paused" || stage === "ready";
}

export function installButton({
	stage,
	starting,
}: {
	stage: UpdateStage | null;
	starting: boolean;
}): { label: string; busy: boolean } {
	switch (stage) {
		case "downloading":
			return {
				label: t("auth.signIn.google.installButton.downloading"),
				busy: true,
			};
		case "verifying":
			return {
				label: t("auth.signIn.google.installButton.verifying"),
				busy: true,
			};
		case "installing":
			return {
				label: t("auth.signIn.google.installButton.installing"),
				busy: true,
			};
		default:
			return {
				label: t("auth.signIn.google.installButton.install"),
				busy: starting,
			};
	}
}

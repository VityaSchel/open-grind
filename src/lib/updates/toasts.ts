import { getVersion } from "@tauri-apps/api/app";
import CheckCircleIcon from "phosphor-svelte/lib/CheckCircleIcon";
import FolderOpenIcon from "phosphor-svelte/lib/FolderOpenIcon";
import InfoIcon from "phosphor-svelte/lib/InfoIcon";
import SealWarningIcon from "phosphor-svelte/lib/SealWarningIcon";
import { toast } from "svelte-sonner";

import { t } from "#lib/i18n/index.ts";
import { openExternalLink } from "#lib/platform/link-opener.ts";
import { ADDON_MESSAGES } from "./addon-messages";
import {
	type AddonKey,
	APP_COMPONENT,
	COMPONENT_REPO,
	type ComponentKey,
} from "./components";
import type { InstallKind, StageView } from "./stage";
import ToastCard from "./ToastCard.svelte";
import UpdateToast from "./UpdateToast.svelte";

const PLACEMENT = { position: "top-center" } as const;
const CARD_CLASS = "update-toast rounded-2xl";
const INSTALLED_TOAST = "update-installed";
const CHECK_RESULT_TOAST = "update-check-result";

function stageToast(component: ComponentKey): string {
	return component === APP_COMPONENT ? "update" : `update:${component}`;
}

export function showStage({
	component = APP_COMPONENT,
	view,
	kind,
	onActivate,
	onCancel,
	onDismiss,
}: {
	component?: ComponentKey;
	view: StageView;
	kind: InstallKind;
	onActivate: () => void;
	onCancel: () => void;
	onDismiss: () => void;
}): void {
	const offered = view.stage === "available" || view.stage === "paused";
	const actionable = offered || view.stage === "ready";
	toast.custom(UpdateToast, {
		...PLACEMENT,
		id: stageToast(component),
		duration: Number.POSITIVE_INFINITY,
		dismissible: offered,
		class: CARD_CLASS,
		onDismiss,
		componentProps: {
			...view,
			component,
			kind,
			onActivate: () => {
				if (actionable) onActivate();
			},
			onCancel,
			onClose: offered ? () => dismissStage(component) : undefined,
		},
	});
}

export function dismissStage(component: ComponentKey = APP_COMPONENT): void {
	toast.dismiss(stageToast(component));
}

export function showProblem({ title, body }: { title: string; body?: string }) {
	toast.custom(ToastCard, {
		...PLACEMENT,
		duration: 8000,
		class: CARD_CLASS,
		componentProps: { icon: SealWarningIcon, tone: "error", title, body },
	});
}

export function showInstallFailed({
	title,
	href,
}: {
	title: string;
	href: string;
}): void {
	toast.custom(ToastCard, {
		...PLACEMENT,
		duration: 30000,
		class: CARD_CLASS,
		componentProps: {
			icon: SealWarningIcon,
			tone: "error",
			title,
			body: t("updates.toasts.downloadFromRelease"),
			onActivate: () => openExternalLink(href),
		},
	});
}

export function showManualInstall(body: string): void {
	toast.custom(ToastCard, {
		...PLACEMENT,
		duration: 30000,
		class: CARD_CLASS,
		componentProps: {
			icon: FolderOpenIcon,
			title: t("updates.toasts.manualInstall"),
			body,
		},
	});
}

export async function showInstalled(): Promise<void> {
	const semver = await getVersion().catch(() => null);
	if (semver === null) return;
	const tag = `v${semver}`;
	toast.custom(ToastCard, {
		...PLACEMENT,
		id: INSTALLED_TOAST,
		duration: 8000,
		class: CARD_CLASS,
		componentProps: {
			icon: CheckCircleIcon,
			title: t("updates.toasts.updatedTo", { tag }),
			body: t("updates.toasts.changelog"),
			onActivate: () =>
				openExternalLink(
					`${COMPONENT_REPO[APP_COMPONENT]}/releases/tag/${tag}`,
				),
		},
	});
}

type AddonInstall = {
	component: AddonKey;
	tag: string | null;
	kind: InstallKind;
};

function addonInstalledTitle({ component, tag, kind }: AddonInstall): string {
	const messages = ADDON_MESSAGES[component];
	const installed = kind === "install";
	if (!tag) return t(installed ? messages.installed : messages.updated);
	const versioned = installed
		? messages.installedVersion
		: messages.updatedVersion;
	return t(versioned, { tag });
}

export function showAddonInstalled({
	component,
	tag,
	kind,
}: AddonInstall): void {
	toast.custom(ToastCard, {
		...PLACEMENT,
		id: `${INSTALLED_TOAST}:${component}`,
		duration: 8000,
		class: CARD_CLASS,
		componentProps: {
			icon: CheckCircleIcon,
			title: addonInstalledTitle({ component, tag, kind }),
			body: tag ? t("updates.toasts.changelog") : undefined,
			onActivate: tag
				? () =>
						openExternalLink(
							`${COMPONENT_REPO[component]}/releases/tag/${tag}`,
						)
				: undefined,
		},
	});
}

function showCheckResult({
	icon,
	title,
}: {
	icon: typeof CheckCircleIcon;
	title: string;
}): void {
	toast.custom(ToastCard, {
		...PLACEMENT,
		id: CHECK_RESULT_TOAST,
		duration: 4000,
		class: CARD_CLASS,
		componentProps: { icon, title },
	});
}

export function showUpToDate(title: string): void {
	showCheckResult({ icon: CheckCircleIcon, title });
}

export function showNotice(title: string): void {
	showCheckResult({ icon: InfoIcon, title });
}

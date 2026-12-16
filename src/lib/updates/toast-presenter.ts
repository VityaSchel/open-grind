import { t } from "#lib/i18n/index.ts";
import { ADDON_MESSAGES } from "./addon-messages";
import { APP_COMPONENT, type ComponentKey } from "./components";
import { problemBody } from "./error-copy";
import { releasePageHref } from "./manual-install";
import type { StagePresenter } from "./stage";
import {
	dismissStage,
	showAddonInstalled,
	showInstalled,
	showInstallFailed,
	showManualInstall,
	showProblem,
	showStage,
	showUpToDate,
} from "./toasts";

function upToDateTitle(component: ComponentKey): string {
	return t(
		component === APP_COMPONENT
			? "updates.toasts.upToDate"
			: ADDON_MESSAGES[component].upToDate,
	);
}

export function toastPresenter(component: ComponentKey): StagePresenter {
	return {
		show: (stage) => showStage({ component, ...stage }),
		dismiss: () => dismissStage(component),
		problem: (title) =>
			showProblem({ title, body: problemBody({ component, title }) }),
		installFailed: ({ title, tag }) =>
			showInstallFailed({
				title,
				href: releasePageHref({ component, tag }),
			}),
		manualInstall: (body) => showManualInstall(body),
		installed: ({ tag, kind }) => {
			if (component === APP_COMPONENT) void showInstalled();
			else showAddonInstalled({ component, tag, kind });
		},
		upToDate: () => showUpToDate(upToDateTitle(component)),
	};
}

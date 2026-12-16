import { showErrorToast } from "#lib/api/error-toast.ts";
import { setLocale, t } from "#lib/i18n/index.ts";
import { toastPresenter } from "#lib/updates/toast-presenter.ts";
import { matchSourceLayout, recordSourceLayout } from "./screenshot-layout";
import { scanView } from "./screenshot-scan";
import { type ScreenshotHooks, screenshotScene } from "./screenshot-scene";

export function installScreenshotHooks(): ScreenshotHooks {
	Object.assign(screenshotScene, window.__openGrindScreenshotScene);
	const hooks: ScreenshotHooks = {
		setLocale,
		setScene: (scene) => {
			Object.assign(screenshotScene, scene);
		},
		showErrorToast,
		updateToasts: toastPresenter,
		updateProblem: ({ component, key }) => {
			toastPresenter(component).problem(t(key));
		},
		updateInstallFailed: ({ component, key, tag }) => {
			toastPresenter(component).installFailed({ title: t(key), tag });
		},
		scan: scanView,
		recordSourceLayout,
		matchSourceLayout,
	};
	window.__openGrindScreenshots = hooks;
	return hooks;
}

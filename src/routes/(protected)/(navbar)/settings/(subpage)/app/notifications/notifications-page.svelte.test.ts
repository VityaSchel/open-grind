// @vitest-environment jsdom

import {
	cleanup,
	fireEvent,
	render,
	screen,
	waitFor,
	within,
} from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { PSEUDO_MESSAGE } from "#lib/i18n/fixtures/pseudo-message.ts";
import { setLocale, SOURCE_LOCALE } from "#lib/i18n/index.ts";
import { failureLabels } from "#lib/push/push-test-helpers.ts";
import { runningOn } from "#lib/test/platform.ts";
import type { PushToken } from "#lib/push/types.ts";
import type * as Capability from "#lib/updates/capability.svelte.ts";
import {
	account,
	addonInstalled,
	addon as addonInstaller,
	checked,
	disabled,
	helper,
	inMode,
	installedFromFdroid,
	installNow,
	opened,
	openExternalLink,
	push,
	resetNotificationsPage,
	showErrorToast,
	stored,
	token,
} from "./notifications-page-test-helpers.svelte";

vi.mock(
	"#lib/push/index.ts",
	async () => (await import("./notifications-page-test-helpers.svelte")).push,
);
vi.mock(
	"#lib/push/helper.ts",
	async () =>
		(await import("./notifications-page-test-helpers.svelte")).helper,
);
vi.mock(
	"#lib/api/settings/account.ts",
	async () =>
		(await import("./notifications-page-test-helpers.svelte")).account,
);
vi.mock(
	"#lib/app-data/preferences.svelte.ts",
	async () =>
		(await import("./notifications-page-test-helpers.svelte")).preferences,
);
vi.mock(
	"#lib/updates/addon.svelte.ts",
	async () =>
		(await import("./notifications-page-test-helpers.svelte")).addon,
);
vi.mock("#lib/updates/capability.svelte.ts", async (importOriginal) => ({
	...(await importOriginal<typeof Capability>()),
	installedFromFdroid: (
		await import("./notifications-page-test-helpers.svelte")
	).installedFromFdroid,
}));
vi.mock("#lib/api/error-toast.ts", async () => ({
	showErrorToast: (await import("./notifications-page-test-helpers.svelte"))
		.showErrorToast,
}));
vi.mock("#lib/platform/link-opener.ts", async () => ({
	openExternalLink: (await import("./notifications-page-test-helpers.svelte"))
		.openExternalLink,
}));
vi.mock("#lib/api/app-lifecycle.svelte.ts", () => ({
	appLifecycle: { active: true },
}));

const NotificationsPage = (await import("./+page.svelte")).default;

const { reconcileNotifications } =
	await import("#lib/push/notifications.svelte.ts");

const UNSUPPORTED = "Notifications aren’t supported on this platform yet.";
const ADDON_DESCRIPTION =
	"Receive Grindr notifications instantly through Firebase. Needs Google Play services or microG.";
const RELAY_DESCRIPTION =
	"Free, secure, private service by Open Grind. Needs a UnifiedPush app, such as ntfy.";
const SLOW_DESCRIPTION =
	"Poll for new notifications periodically in the background using Android’s native scheduler.";

beforeEach(resetNotificationsPage);

afterEach(() => {
	cleanup();
	vi.unstubAllEnvs();
});

describe("the notifications page", () => {
	it("says on iOS that notifications aren’t supported on this platform yet", async () => {
		runningOn("ios");

		render(NotificationsPage);

		expect(await screen.findByText(UNSUPPORTED)).toBeTruthy();
		expect(helper.helperState).toHaveBeenCalledOnce();
		expect(screen.queryByText("Fast Mode")).toBeNull();
		expect(screen.queryByRole("switch")).toBeNull();
		expect(screen.queryByRole("listbox")).toBeNull();
	});

	it("says on iOS that notifications aren’t supported when the helper state can’t be read", async () => {
		runningOn("ios");
		helper.helperState.mockRejectedValue(new Error("no answer"));

		render(NotificationsPage);

		expect(await screen.findByText(UNSUPPORTED)).toBeTruthy();
		expect(screen.queryByText("Fast Mode")).toBeNull();
	});

	it.each([
		["notInstalled", "Needs the Open Grind Notifications app"],
		["unavailable", "Not available in this build"],
		["off", "Get instant notifications through Open Grind Notifications"],
		["paired", "Delivered by Open Grind Notifications"],
		["outdated", "Update Open Grind to keep Fast Mode notifications."],
	] as const)(
		"offers the helper’s Fast Mode on a self-signed iOS build in %s",
		async (state, description) => {
			runningOn("ios");
			helper.helperState.mockResolvedValue(state);

			render(NotificationsPage);

			expect(await screen.findByText(description)).toBeTruthy();
			expect(screen.getByText("Fast Mode")).toBeTruthy();
			expect(screen.queryByText(UNSUPPORTED)).toBeNull();
			expect(screen.queryByRole("switch")).toBeNull();
			expect(screen.queryByRole("listbox")).toBeNull();
		},
	);

	it("keeps Android’s settings without asking for the helper", async () => {
		await opened(NotificationsPage);

		expect(helper.helperState).not.toHaveBeenCalled();
		expect(screen.queryByText(UNSUPPORTED)).toBeNull();
		expect(
			screen.queryByText(
				"Get instant notifications through Open Grind Notifications",
			),
		).toBeNull();
	});

	it.each(["macos", "windows", "linux"] as const)(
		"offers the switch and both categories on %s, with no delivery modes",
		async (platform) => {
			runningOn(platform);

			render(NotificationsPage);

			await screen.findByRole("switch", { name: "Received taps" });
			expect(
				screen.getByRole("switch", { name: "Enable notifications" }),
			).toBeTruthy();
			expect(
				screen.getByRole("switch", { name: "New messages" }),
			).toBeTruthy();
			expect(screen.queryByRole("listbox")).toBeNull();
			expect(helper.helperState).not.toHaveBeenCalled();
			expect(screen.queryByText(UNSUPPORTED)).toBeNull();
			expect(screen.queryByText("Fast Mode")).toBeNull();
		},
	);

	it("opens turned on in Slow mode with every editable control usable", async () => {
		const { master, delivery, addon, relay, slow, messages } =
			await opened(NotificationsPage);

		expect(checked(master)).toBe("true");
		expect(delivery.hasAttribute("data-disabled")).toBe(false);
		expect(checked(slow)).toBe("true");
		expect(checked(addon)).toBe("false");
		expect(checked(relay)).toBe("false");
		for (const control of [addon, relay, slow, messages])
			expect(disabled(control)).toBe(false);
		expect(screen.queryByRole("status", { hidden: true })).toBeNull();
	});

	it("disables every delivery option while notifications are off", async () => {
		stored.notificationsEnabled = false;
		const { master, delivery, addon, relay, slow } =
			await opened(NotificationsPage);

		expect(checked(master)).toBe("false");
		expect(delivery.hasAttribute("data-disabled")).toBe(true);
		expect(disabled(addon)).toBe(true);
		expect(disabled(relay)).toBe(true);
		expect(disabled(slow)).toBe(true);
	});

	it("shows no spinner while notifications turn off", async () => {
		const teardown = Promise.withResolvers<void>();
		push.setNotificationsEnabled.mockReturnValueOnce(teardown.promise);
		const { master, delivery } = await opened(NotificationsPage);

		await fireEvent.click(master);

		expect(delivery.hasAttribute("data-disabled")).toBe(true);
		expect(screen.queryByRole("status", { hidden: true })).toBeNull();
		teardown.resolve();
		await waitFor(() => expect(stored.notificationsEnabled).toBe(false));
	});

	it("locks every delivery option while notifications turn back on in Fast mode", async () => {
		stored.notificationsEnabled = false;
		inMode("fast");
		await reconcileNotifications();
		const minting = Promise.withResolvers<PushToken>();
		push.mintPushToken.mockReturnValueOnce(minting.promise);
		const { master, delivery } = await opened(NotificationsPage);

		await fireEvent.click(master);
		await waitFor(() => expect(stored.notificationsEnabled).toBe(true));

		expect(delivery.hasAttribute("data-disabled")).toBe(true);
		minting.resolve(token);
		await waitFor(() =>
			expect(delivery.hasAttribute("data-disabled")).toBe(false),
		);
		expect(account.registerPushToken).toHaveBeenCalledWith(token);
	});
});

describe("choosing the FCM service add-on", () => {
	it("spins on the add-on only while it registers, then selects it", async () => {
		const registration = Promise.withResolvers<void>();
		account.registerPushToken.mockReturnValueOnce(registration.promise);
		const { addon, slow } = await opened(NotificationsPage);

		await fireEvent.click(addon);

		expect(
			await within(addon).findByRole("status", { hidden: true }),
		).toBeTruthy();
		expect(within(slow).queryByRole("status", { hidden: true })).toBeNull();
		expect(checked(slow)).toBe("true");
		registration.resolve();
		await waitFor(() => expect(checked(addon)).toBe("true"));
		expect(screen.queryByRole("status", { hidden: true })).toBeNull();
	});

	it("keeps spinning on the add-on when the page is reopened mid-registration", async () => {
		const registration = Promise.withResolvers<void>();
		account.registerPushToken.mockReturnValueOnce(registration.promise);
		await fireEvent.click((await opened(NotificationsPage)).addon);
		await screen.findByRole("status", { hidden: true });
		cleanup();

		const { addon } = await opened(NotificationsPage);

		expect(
			within(addon).getByRole("status", { hidden: true }),
		).toBeTruthy();
		registration.resolve();
		await waitFor(() => expect(checked(addon)).toBe("true"));
	});

	it("stays on Slow mode when registering fails", async () => {
		account.registerPushToken.mockRejectedValueOnce(new Error("offline"));
		const { addon, slow } = await opened(NotificationsPage);

		await fireEvent.click(addon);

		await waitFor(() =>
			expect(showErrorToast).toHaveBeenCalledWith(
				expect.objectContaining({
					label: failureLabels.enableFastMode,
				}),
			),
		);
		expect(checked(slow)).toBe("true");
		expect(push.setMode).not.toHaveBeenCalled();
		expect(screen.queryByRole("status", { hidden: true })).toBeNull();
	});

	it("shows no spinner while switching back to Slow mode", async () => {
		inMode("fast");
		await reconcileNotifications();
		const switching = Promise.withResolvers<void>();
		push.setMode.mockReturnValueOnce(switching.promise);
		const { delivery, addon, slow } = await opened(NotificationsPage);
		expect(checked(addon)).toBe("true");

		await fireEvent.click(slow);

		await waitFor(() =>
			expect(delivery.hasAttribute("data-disabled")).toBe(true),
		);
		expect(screen.queryByRole("status", { hidden: true })).toBeNull();
		switching.resolve();
		await waitFor(() => expect(checked(slow)).toBe("true"));
		expect(account.unregisterPushToken).toHaveBeenCalledWith(token.token);
	});
});

describe("choosing push.opengrind.org + UnifiedPush", () => {
	it("asks for consent first, with nothing loading and Slow Mode still selected", async () => {
		const { relay, slow } = await opened(NotificationsPage);

		await fireEvent.click(relay);

		expect(
			await screen.findByRole("dialog", {
				name: "Turn on notifications?",
			}),
		).toBeTruthy();
		expect(checked(slow)).toBe("true");
		expect(screen.queryByRole("status", { hidden: true })).toBeNull();
		expect(push.enableRelay).not.toHaveBeenCalled();
	});

	it("hands focus back to the selected option when the consent closes", async () => {
		const { relay, slow } = await opened(NotificationsPage);
		relay.focus();
		await fireEvent.click(relay);
		const sheet = await screen.findByRole("dialog", {
			name: "Turn on notifications?",
		});
		await waitFor(() =>
			expect(sheet.contains(document.activeElement)).toBe(true),
		);

		await fireEvent.click(
			within(sheet).getByRole("button", { name: "Cancel" }),
		);

		await waitFor(() => expect(document.activeElement).toBe(slow));
	});
});

describe("a missing FCM service", () => {
	beforeEach(() => {
		push.fcmServiceInstalled.mockResolvedValue(false);
	});

	it("asks before installing it, with no pending state and Slow mode still selected", async () => {
		const { addon, slow } = await opened(NotificationsPage);

		await fireEvent.click(addon);
		const dialog = await screen.findByRole("alertdialog", {
			name: "Install push notifications add-on",
		});

		expect(dialog.textContent.replace(/\s+/g, " ")).toContain(
			"To enable Fast Mode, install the Open Grind FCM service. It includes Google’s proprietary Firebase library and needs Google Play services or microG, so it isn’t installed by default.",
		);
		expect(checked(slow)).toBe("true");
		expect(screen.queryByRole("status", { hidden: true })).toBeNull();
		await fireEvent.click(
			within(dialog).getByRole("button", { name: "Continue" }),
		);
		expect(installNow).toHaveBeenCalledOnce();
		expect(openExternalLink).not.toHaveBeenCalled();
		await waitFor(() =>
			expect(screen.queryByRole("alertdialog")).toBeNull(),
		);
		expect(checked(slow)).toBe("true");
		expect(screen.queryByRole("status", { hidden: true })).toBeNull();
	});

	it("says the add-on bypasses F-Droid's checks only on an F-Droid install", async () => {
		const notice =
			"By installing it, you choose to bypass F-Droid’s checks.";
		installedFromFdroid.mockReturnValue(true);
		const { addon } = await opened(NotificationsPage);

		await fireEvent.click(addon);
		const dialog = await screen.findByRole("alertdialog", {
			name: "Install push notifications add-on",
		});

		expect(dialog.textContent.replace(/\s+/g, " ")).toContain(
			`so it isn’t installed by default. ${notice}`,
		);
	});

	it("leaves F-Droid out of the add-on dialog on other installs", async () => {
		const { addon } = await opened(NotificationsPage);

		await fireEvent.click(addon);
		const dialog = await screen.findByRole("alertdialog", {
			name: "Install push notifications add-on",
		});

		expect(dialog.textContent).not.toContain("F-Droid");
	});

	it.each(["Cancel", "Continue"])(
		"stays closed after %s instead of reselecting the add-on from the focus it hands back",
		async (button) => {
			const { addon, slow } = await opened(NotificationsPage);
			addon.focus();
			await fireEvent.click(addon);
			const dialog = await screen.findByRole("alertdialog", {
				name: "Install push notifications add-on",
			});
			await waitFor(() =>
				expect(dialog.contains(document.activeElement)).toBe(true),
			);
			const checks = push.fcmServiceInstalled.mock.calls.length;

			await fireEvent.click(
				within(dialog).getByRole("button", { name: button }),
			);

			await waitFor(() => expect(document.activeElement).toBe(slow));
			expect(screen.queryByRole("alertdialog")).toBeNull();
			expect(push.fcmServiceInstalled).toHaveBeenCalledTimes(checks);
			expect(checked(slow)).toBe("true");
		},
	);

	it("switches to the add-on when the install finishes after the page was left", async () => {
		await fireEvent.click((await opened(NotificationsPage)).addon);
		await fireEvent.click(
			await screen.findByRole("button", { name: "Continue" }),
		);
		cleanup();
		push.fcmServiceInstalled.mockResolvedValue(true);

		await addonInstalled();

		expect(checked((await opened(NotificationsPage)).addon)).toBe("true");
		expect(account.registerPushToken).toHaveBeenCalledOnce();
	});

	it.each([
		[
			"play",
			"https://opengrind.org/guides/notifications#android-fast-mode",
		],
		["", "https://git.opengrind.org/open-grind/fcm-service/releases"],
	])(
		"opens %j's guide in the browser when this build can't install add-ons: %s",
		async (store, href) => {
			vi.stubEnv("OPEN_GRIND_STORE", store);
			addonInstaller.addonInstallerAvailable.mockReturnValue(false);
			const { addon, slow } = await opened(NotificationsPage);

			await fireEvent.click(addon);
			const dialog = await screen.findByRole("alertdialog", {
				name: "Install push notifications add-on",
			});

			await fireEvent.click(
				within(dialog).getByRole("button", { name: "Continue" }),
			);
			expect(openExternalLink).toHaveBeenCalledExactlyOnceWith(href);
			expect(installNow).not.toHaveBeenCalled();
			await waitFor(() =>
				expect(screen.queryByRole("alertdialog")).toBeNull(),
			);
			expect(checked(slow)).toBe("true");
		},
	);
});

describe("the notifications copy", () => {
	afterEach(() => setLocale({ locale: SOURCE_LOCALE }));

	it("describes every delivery option and recommends only the add-on", async () => {
		const { addon, relay, slow } = await opened(NotificationsPage);

		expect(within(addon).getByText(ADDON_DESCRIPTION)).toBeTruthy();
		expect(within(addon).getByText("Recommended")).toBeTruthy();
		expect(within(relay).getByText(RELAY_DESCRIPTION)).toBeTruthy();
		expect(within(relay).queryByText("Recommended")).toBeNull();
		expect(within(slow).getByText(SLOW_DESCRIPTION)).toBeTruthy();
		expect(within(slow).queryByText("Recommended")).toBeNull();
	});

	it("follows the active locale", async () => {
		const { master, delivery, addon, relay, slow, messages, taps } =
			await opened(NotificationsPage);
		const copy = [
			...[master, messages, taps].map((control) =>
				control.closest("label"),
			),
			within(addon).getByText("FCM service add-on"),
			within(addon).getByText("Recommended"),
			within(addon).getByText(ADDON_DESCRIPTION),
			within(relay).getByText("push.opengrind.org + UnifiedPush"),
			within(relay).getByText(RELAY_DESCRIPTION),
			within(slow).getByText("Slow Mode"),
			within(slow).getByText(SLOW_DESCRIPTION),
		];

		await setLocale({ locale: "en-XA" });

		expect(delivery.getAttribute("aria-label")).toMatch(PSEUDO_MESSAGE);
		for (const element of copy)
			expect(element?.textContent.trim()).toMatch(PSEUDO_MESSAGE);
	});

	it("words the add-on dialog in the active locale", async () => {
		push.fcmServiceInstalled.mockResolvedValue(false);
		installedFromFdroid.mockReturnValue(true);
		await fireEvent.click((await opened(NotificationsPage)).addon);
		const dialog = await screen.findByRole("alertdialog", {
			name: "Install push notifications add-on",
		});

		await setLocale({ locale: "en-XA" });

		expect(
			screen.getByRole("alertdialog", {
				name: PSEUDO_MESSAGE,
				description: PSEUDO_MESSAGE,
			}),
		).toBe(dialog);
		for (const button of within(dialog).getAllByRole("button"))
			expect(button.textContent.trim()).toMatch(PSEUDO_MESSAGE);
	});

	it("says on iOS that notifications are unsupported in the active locale", async () => {
		runningOn("ios");
		render(NotificationsPage);
		await screen.findByText(UNSUPPORTED);

		await setLocale({ locale: "en-XA" });

		expect(screen.getByText(PSEUDO_MESSAGE)).toBeTruthy();
	});
});

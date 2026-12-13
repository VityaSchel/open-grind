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

import { runBackGestureHandlers } from "#lib/platform/back-gesture-event.svelte.ts";
import { relaySetupReached } from "#lib/push/delivery.svelte.ts";
import { failureLabels } from "#lib/push/push-test-helpers.ts";
import type * as Capability from "#lib/updates/capability.svelte.ts";
import {
	checked,
	opened,
	openExternalLink,
	push,
	PushFailure,
	resetNotificationsPage,
	showErrorToast,
} from "./notifications-page-test-helpers.svelte";

vi.mock(
	"#lib/push/index.ts",
	async () => (await import("./notifications-page-test-helpers.svelte")).push,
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

const TITLE = "Turn on notifications?";
const BODY =
	"Open Grind’s server securely processes your Grindr notifications, which can reveal your sexual orientation. Turn notifications off anytime to withdraw consent.";

beforeEach(resetNotificationsPage);
afterEach(cleanup);

async function consent() {
	const page = await opened(NotificationsPage);
	await fireEvent.click(page.relay);
	const sheet = await screen.findByRole("dialog", { name: TITLE });
	return {
		...page,
		sheet,
		agree: within(sheet).getByRole("button", {
			name: "Agree and continue",
		}),
		cancel: within(sheet).getByRole("button", { name: "Cancel" }),
	};
}

function progress(sheet: HTMLElement): HTMLElement {
	const region = sheet.querySelector<HTMLElement>(
		'[data-slot="relay-consent-progress"]',
	);
	if (region === null) throw new Error("The progress region is missing");
	return region;
}

describe("the push server consent", () => {
	it("is a drawer with a drag handle that asks in the agreed words", async () => {
		const { sheet } = await consent();

		expect(sheet.dataset.slot).toBe("drawer-content");
		expect(
			sheet.querySelector('[data-slot="drawer-handle"]'),
		).not.toBeNull();
		expect(screen.getByRole("dialog", { description: BODY })).toBe(sheet);
		expect(
			within(sheet)
				.getAllByRole("button")
				.map((button) => button.textContent.trim()),
		).toEqual(["Cancel", "Agree and continue"]);
	});

	it.each([
		["Learn more", "https://opengrind.org/guides/push-service"],
		["Privacy Policy", "https://opengrind.org/privacy#push-opengrind-org"],
	])("opens %s in the browser", async (name, href) => {
		const { sheet } = await consent();

		await fireEvent.click(within(sheet).getByRole("link", { name }));

		expect(openExternalLink).toHaveBeenCalledExactlyOnceWith(href);
	});

	it("names a self-hosted server without claiming security and links neither the guide nor a policy", async () => {
		push.pushServer.mockResolvedValue({
			host: "push.example.net",
			official: false,
			privacyPolicy: null,
		});
		const { reconcileNotifications } =
			await import("#lib/push/notifications.svelte.ts");
		await reconcileNotifications();
		render(NotificationsPage);

		await fireEvent.click(
			await screen.findByRole("option", { name: /^push\.example\.net/ }),
		);
		const sheet = await screen.findByRole("dialog", { name: TITLE });

		expect(
			screen.getByRole("dialog", {
				description:
					"push.example.net processes your Grindr notifications, which can reveal your sexual orientation. Turn notifications off anytime to withdraw consent.",
			}),
		).toBe(sheet);
		expect(within(sheet).queryAllByRole("link")).toEqual([]);
		expect(
			sheet.querySelector('[data-slot="relay-consent-links"]'),
		).toBeNull();
	});

	it("keeps the previous option and tells Android nothing on Cancel", async () => {
		const { cancel, slow } = await consent();

		await fireEvent.click(cancel);

		await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
		expect(checked(slow)).toBe("true");
		expect(push.enableRelay).not.toHaveBeenCalled();
		expect(push.setMode).not.toHaveBeenCalled();
	});

	it("closes on the back gesture like Cancel", async () => {
		const { slow } = await consent();

		runBackGestureHandlers();

		await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
		expect(checked(slow)).toBe("true");
		expect(push.enableRelay).not.toHaveBeenCalled();
	});

	it("spins on Agree and locks only Agree while it sets up", async () => {
		const setup = Promise.withResolvers<void>();
		push.enableRelay.mockReturnValueOnce(setup.promise);
		const { agree, cancel } = await consent();

		await fireEvent.click(agree);

		await waitFor(() =>
			expect(agree.getAttribute("aria-busy")).toBe("true"),
		);
		expect(
			within(agree).getByRole("status", { hidden: true }),
		).toBeTruthy();
		expect(agree.matches(":disabled")).toBe(true);
		expect(cancel.matches(":disabled")).toBe(false);
		setup.resolve();
		await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
	});

	it("shows the stage the setup reached under Agree while it sets up", async () => {
		const setup = Promise.withResolvers<void>();
		push.enableRelay.mockReturnValueOnce(setup.promise);
		const { sheet, agree } = await consent();

		const region = progress(sheet);
		expect(region.getAttribute("aria-live")).toBe("polite");
		await fireEvent.click(agree);
		await waitFor(() =>
			expect(agree.getAttribute("aria-busy")).toBe("true"),
		);
		expect(region.textContent.trim()).toBe("");
		relaySetupReached("waiting-for-distributor");

		await waitFor(() =>
			expect(progress(sheet).textContent.trim()).toBe(
				"Waiting for your UnifiedPush app…",
			),
		);
		relaySetupReached("waiting-for-proof");
		await waitFor(() =>
			expect(progress(sheet).textContent.trim()).toBe(
				"Waiting for the test notification…",
			),
		);
		expect(progress(sheet)).toBe(region);
		setup.resolve();
		await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
	});

	it("shows no stage while idle and drops it once the setup fails", async () => {
		const setup = Promise.withResolvers<void>();
		push.enableRelay.mockReturnValueOnce(setup.promise);
		relaySetupReached("checking-server");
		const { sheet, agree } = await consent();

		expect(progress(sheet).textContent.trim()).toBe("");
		await fireEvent.click(agree);
		await waitFor(() =>
			expect(agree.getAttribute("aria-busy")).toBe("true"),
		);
		expect(progress(sheet).textContent.trim()).toBe("");
		relaySetupReached("waiting-for-token");
		await waitFor(() =>
			expect(progress(sheet).textContent.trim()).toBe(
				"Waiting for Google…",
			),
		);
		setup.reject(new PushFailure("relayServerUnavailable"));

		await waitFor(() =>
			expect(agree.getAttribute("aria-busy")).toBe("false"),
		);
		expect(screen.getByRole("dialog", { name: TITLE })).toBe(sheet);
		expect(progress(sheet).textContent.trim()).toBe("");
	});

	it.each([
		[
			"Cancel",
			async ({ cancel }: Awaited<ReturnType<typeof consent>>) => {
				await fireEvent.click(cancel);
			},
		],
		[
			"the back gesture",
			() => {
				runBackGestureHandlers();
				return Promise.resolve();
			},
		],
	])("stops the setup on %s while it sets up", async (_, dismiss) => {
		const setup = Promise.withResolvers<void>();
		push.enableRelay.mockReturnValueOnce(setup.promise);
		push.cancelRelaySetup.mockImplementationOnce(() => {
			setup.reject(new PushFailure("relayCancelled"));
			return Promise.resolve();
		});
		const shown = await consent();
		await fireEvent.click(shown.agree);
		await waitFor(() =>
			expect(shown.agree.getAttribute("aria-busy")).toBe("true"),
		);

		await dismiss(shown);

		await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
		expect(push.cancelRelaySetup).toHaveBeenCalledOnce();
		await waitFor(() =>
			expect(shown.relay.getAttribute("aria-busy")).toBe("false"),
		);
		expect(checked(shown.slow)).toBe("true");
		expect(push.registerRelay).not.toHaveBeenCalled();
		expect(showErrorToast).not.toHaveBeenCalled();
	});

	it("turns Fast Mode on through the server, selects its row and closes once agreed", async () => {
		const { agree, relay } = await consent();

		await fireEvent.click(agree);

		await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
		expect(checked(relay)).toBe("true");
		expect(push.enableRelay).toHaveBeenCalledOnce();
		expect(push.registerRelay).toHaveBeenCalledOnce();
		expect(push.setMode).toHaveBeenCalledWith("fast");
	});

	it("stays open, idle and on Slow Mode with a toast when Android can't set it up", async () => {
		push.enableRelay.mockRejectedValueOnce(
			new PushFailure("unsupportedPlatform"),
		);
		const { sheet, agree, slow } = await consent();

		await fireEvent.click(agree);

		await waitFor(() =>
			expect(showErrorToast).toHaveBeenCalledWith(
				expect.objectContaining({
					label: failureLabels.enableFastMode,
				}),
			),
		);
		expect(screen.getByRole("dialog", { name: TITLE })).toBe(sheet);
		expect(agree.getAttribute("aria-busy")).toBe("false");
		expect(agree.matches(":disabled")).toBe(false);
		expect(checked(slow)).toBe("true");
	});

	it("isn't asked again while the server is still set up", async () => {
		push.relayStatus.mockResolvedValue({
			paired: true,
			broken: null,
			stopped: null,
		});
		const { relay } = await opened(NotificationsPage);

		await fireEvent.click(relay);

		await waitFor(() => expect(checked(relay)).toBe("true"));
		expect(screen.queryByRole("dialog")).toBeNull();
		expect(push.enableRelay).not.toHaveBeenCalled();
	});
});

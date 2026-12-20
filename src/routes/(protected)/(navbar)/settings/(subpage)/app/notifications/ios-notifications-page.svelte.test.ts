// @vitest-environment jsdom

import {
	cleanup,
	fireEvent,
	render,
	screen,
	waitFor,
	within,
} from "@testing-library/svelte";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import {
	checked,
	disabled,
	push,
	resetNotificationsPage,
	stored,
} from "./notifications-page-test-helpers.svelte";

vi.mock(
	"#lib/push/index.ts",
	async () => (await import("./notifications-page-test-helpers.svelte")).push,
);
vi.mock("#lib/push/ios-delivery.svelte.ts", () => ({
	deliversDirectlyOnIos: () => true,
	deliversThroughHelperOnIos: () => false,
}));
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
vi.mock("#lib/api/error-toast.ts", async () => ({
	showErrorToast: (await import("./notifications-page-test-helpers.svelte"))
		.showErrorToast,
}));
vi.mock("#lib/api/app-lifecycle.svelte.ts", () => ({
	appLifecycle: { active: true },
}));

const NotificationsPage = (await import("./+page.svelte")).default;

beforeEach(async () => {
	await resetNotificationsPage();
	runningOn("ios");
	stored.notificationsEnabled = false;
	push.currentFastSource.mockResolvedValue(null);
});

afterEach(() => {
	cleanup();
	resetPlatform();
});

async function switchedOn() {
	render(NotificationsPage);
	const master = await screen.findByRole("switch", {
		name: "Enable notifications",
	});
	const server = screen.getByRole("option", {
		name: /^push\.opengrind\.org/,
	});
	expect(checked(master)).toBe("false");
	expect(checked(server)).toBe("true");
	expect(disabled(server)).toBe(true);
	await fireEvent.click(master);
	const sheet = await screen.findByRole("dialog", {
		name: "Turn on notifications?",
	});
	expect(checked(master)).toBe("false");
	return { master, server, sheet };
}

it("turns on with the push server selected after one switch and one agreement", async () => {
	const { master, server, sheet } = await switchedOn();

	await fireEvent.click(
		within(sheet).getByRole("button", { name: "Agree and continue" }),
	);

	await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
	expect(checked(master)).toBe("true");
	expect(checked(server)).toBe("true");
	expect(disabled(server)).toBe(false);
	expect(push.enableRelay).toHaveBeenCalledOnce();
});

it("leaves the switch off and usable when the consent is canceled", async () => {
	const { master, sheet } = await switchedOn();

	await fireEvent.click(
		within(sheet).getByRole("button", { name: "Cancel" }),
	);

	await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
	expect(checked(master)).toBe("false");
	expect(disabled(master)).toBe(false);
	expect(push.enableRelay).not.toHaveBeenCalled();
});

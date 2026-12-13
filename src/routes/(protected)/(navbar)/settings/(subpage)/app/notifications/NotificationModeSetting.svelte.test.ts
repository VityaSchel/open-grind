// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { notificationState } from "#lib/push/notification-state.svelte.ts";
import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import type * as Preferences from "#lib/app-data/preferences.svelte.ts";
import type { DeliveryOption } from "#lib/push/types.ts";
import NotificationModeSetting from "./NotificationModeSetting.svelte";

const { selectDelivery, deliversDirectlyOnIos } = vi.hoisted(() => ({
	selectDelivery: vi.fn<(option: DeliveryOption) => Promise<void>>(),
	deliversDirectlyOnIos: vi.fn(() => false),
}));

vi.mock("#lib/push/delivery.svelte.ts", () => ({
	selectDelivery,
	agreeToRelay: vi.fn(),
	dismissRelayConsent: vi.fn(),
	continueToAddon: vi.fn(),
	dismissAddonDialog: vi.fn(),
}));
vi.mock("#lib/push/ios-delivery.svelte.ts", () => ({
	deliversDirectlyOnIos,
	hydrateIosDelivery: vi.fn(),
}));
vi.mock("#lib/app-data/preferences.svelte.ts", async (importOriginal) => ({
	...(await importOriginal<typeof Preferences>()),
	preferencesSnapshot: () => ({ notificationsEnabled: true }),
}));

const PUSH_SERVER = {
	host: "push.opengrind.org",
	official: true,
	privacyPolicy: "https://opengrind.org/privacy#push-opengrind-org",
};

function option(name: RegExp): HTMLElement {
	return screen.getByRole("option", { name });
}

const addon = () => option(/^FCM service add-on/);
const relay = () => option(/^push\.opengrind\.org \+ UnifiedPush/);
const slow = () => option(/^Slow Mode/);

beforeEach(() => {
	runningOn("android");
	Object.assign(notificationState, {
		mode: "slow",
		phase: "idle",
		enabling: null,
		permissionPending: false,
		addonDialog: null,
		fastSource: null,
		playServices: true,
		pushServer: PUSH_SERVER,
		relayConsentOpen: false,
	});
	selectDelivery.mockReset();
	deliversDirectlyOnIos.mockReturnValue(false);
});

afterEach(() => {
	cleanup();
	resetPlatform();
});

describe("the delivery options", () => {
	it("lists the add-on, the push server and Slow Mode where Google Play services or microG exist", () => {
		render(NotificationModeSetting);

		expect(screen.getAllByRole("option")).toEqual([
			addon(),
			relay(),
			slow(),
		]);
		expect(addon().textContent).toContain("Recommended");
		expect(relay().textContent).not.toContain("Recommended");
	});

	it("leaves the add-on out and recommends the push server without Google Play services or microG", () => {
		notificationState.playServices = false;
		render(NotificationModeSetting);

		expect(screen.getAllByRole("option")).toEqual([relay(), slow()]);
		expect(relay().textContent).toContain("Recommended");
		expect(slow().textContent).not.toContain("Recommended");
	});

	it("keeps the add-on while Google Play services are still unknown", () => {
		notificationState.playServices = null;
		render(NotificationModeSetting);

		expect(screen.getAllByRole("option")).toHaveLength(3);
	});

	it("names the push server by the host the app is built for", () => {
		notificationState.pushServer = {
			host: "push.example.net",
			official: false,
			privacyPolicy: null,
		};
		render(NotificationModeSetting);

		expect(
			screen.getByRole("option", {
				name: /^push\.example\.net \+ UnifiedPush/,
			}),
		).toBeTruthy();
	});

	it("describes a self-hosted server only by the UnifiedPush app it needs", () => {
		notificationState.pushServer = {
			host: "push.example.net",
			official: false,
			privacyPolicy: null,
		};
		render(NotificationModeSetting);

		const server = option(/^push\.example\.net \+ UnifiedPush/);
		expect(
			server.querySelector('[data-slot="item-description"]')?.textContent,
		).toBe("Needs a UnifiedPush app, such as ntfy.");
		expect(server.textContent).not.toContain("Open Grind");
	});

	it("offers no push server row until the app knows which server it is built for", () => {
		notificationState.pushServer = null;
		render(NotificationModeSetting);

		expect(screen.getAllByRole("option")).toEqual([addon(), slow()]);
	});

	it("selects the source Fast Mode uses, or Slow Mode", () => {
		Object.assign(notificationState, { mode: "fast", fastSource: "relay" });
		render(NotificationModeSetting);

		expect(relay().getAttribute("aria-selected")).toBe("true");
		expect(addon().getAttribute("aria-selected")).toBe("false");
		expect(slow().getAttribute("aria-selected")).toBe("false");
	});

	it("nests nothing interactive in an option", () => {
		render(NotificationModeSetting);

		for (const element of screen.getAllByRole("option"))
			expect(
				element.querySelector(
					"a, button, input, select, textarea, [tabindex]",
				),
			).toBeNull();
	});
});

describe("the delivery option list from the keyboard", () => {
	it("is one Tab stop that rests on the selected option", () => {
		render(NotificationModeSetting);

		expect(slow().getAttribute("tabindex")).toBe("0");
		expect(addon().getAttribute("tabindex")).toBe("-1");
		expect(relay().getAttribute("tabindex")).toBe("-1");
	});

	it("moves focus with the arrow keys without changing the option", async () => {
		render(NotificationModeSetting);
		slow().focus();

		await fireEvent.keyDown(slow(), { key: "ArrowDown" });
		await tick();

		expect(document.activeElement).toBe(addon());
		expect(slow().getAttribute("aria-selected")).toBe("true");
		expect(addon().getAttribute("aria-selected")).toBe("false");
		expect(selectDelivery).not.toHaveBeenCalled();
	});

	it("keeps focus on the chosen option and spins only there while it applies", async () => {
		const applying = Promise.withResolvers<void>();
		selectDelivery.mockImplementation(() => {
			notificationState.enabling = "addon";
			return applying.promise;
		});
		render(NotificationModeSetting);
		addon().focus();

		await fireEvent.click(addon(), { detail: 0 });
		await tick();

		expect(selectDelivery).toHaveBeenCalledWith("addon");
		expect(document.activeElement).toBe(addon());
		expect(addon().getAttribute("aria-disabled")).toBe("true");
		expect(addon().getAttribute("aria-busy")).toBe("true");
		expect(relay().getAttribute("aria-busy")).toBe("false");
		expect(addon().hasAttribute("disabled")).toBe(false);
		expect(slow().hasAttribute("disabled")).toBe(false);
		applying.resolve();
	});

	it("ignores a choice while another option is still applying", async () => {
		notificationState.phase = "working";
		render(NotificationModeSetting);
		relay().focus();

		await fireEvent.click(relay(), { detail: 0 });

		expect(selectDelivery).not.toHaveBeenCalled();
		expect(document.activeElement).toBe(relay());
	});
});

describe("the delivery options of an iOS build that delivers directly", () => {
	beforeEach(() => {
		runningOn("ios");
		deliversDirectlyOnIos.mockReturnValue(true);
	});

	it("lists only the push server by its host, without UnifiedPush or Slow Mode", () => {
		render(NotificationModeSetting);

		const server = option(/^push\.opengrind\.org/);
		expect(screen.getAllByRole("option")).toEqual([server]);
		expect(server.textContent).not.toContain("Recommended");
		expect(server.textContent).toContain(
			"Free, secure, private service by Open Grind.",
		);
		expect(server.textContent).not.toContain("UnifiedPush");
	});

	it("lists a self-hosted server by its host alone, without a description", () => {
		notificationState.pushServer = {
			host: "push.example.net",
			official: false,
			privacyPolicy: null,
		};
		render(NotificationModeSetting);

		const server = option(/^push\.example\.net/);
		expect(screen.getAllByRole("option")).toEqual([server]);
		expect(server.textContent.trim()).toBe("push.example.net");
		expect(
			server.querySelector('[data-slot="item-description"]'),
		).toBeNull();
	});

	it("asks for consent with the wording that names Apple in the US", async () => {
		notificationState.relayConsentOpen = true;
		render(NotificationModeSetting);
		await tick();

		expect(
			await screen.findByText(
				"Open Grind’s server securely processes your Grindr notifications, which can reveal your sexual orientation, and sends them through Apple in the US, where EU data protection may not apply. Turn notifications off anytime to withdraw consent.",
			),
		).toBeTruthy();
		expect(
			screen.getByRole("link", { name: "Privacy Policy" }),
		).toBeTruthy();
	});

	it("asks for consent naming a self-hosted server and Apple in the US, without links", async () => {
		notificationState.pushServer = {
			host: "push.example.net",
			official: false,
			privacyPolicy: null,
		};
		notificationState.relayConsentOpen = true;
		render(NotificationModeSetting);
		await tick();

		expect(
			await screen.findByText(
				"push.example.net processes your Grindr notifications, which can reveal your sexual orientation, and sends them through Apple in the US, where EU data protection may not apply. Turn notifications off anytime to withdraw consent.",
			),
		).toBeTruthy();
		expect(screen.queryAllByRole("link")).toEqual([]);
	});
});

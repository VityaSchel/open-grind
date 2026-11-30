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
import type { HelperState } from "#lib/push/helper.ts";
import HelperFastModeSetting from "./HelperFastModeSetting.svelte";

const mocks = vi.hoisted(() => ({
	helperState: vi.fn<() => Promise<HelperState>>(),
	turnOnHelper: vi.fn<() => Promise<HelperState>>(),
	cancelHelperPairing: vi.fn<() => Promise<HelperState>>(),
	turnOffHelper: vi.fn<() => Promise<HelperState>>(),
	followHelperState:
		vi.fn<(handler: (state: HelperState) => void) => () => void>(),
	followHelperNotices: vi.fn(),
	stopFollowingState: vi.fn(),
	showErrorToast: vi.fn(),
	openExternalLink: vi.fn(),
}));

vi.mock("#lib/push/helper.ts", () => ({
	helperState: mocks.helperState,
	turnOnHelper: mocks.turnOnHelper,
	cancelHelperPairing: mocks.cancelHelperPairing,
	turnOffHelper: mocks.turnOffHelper,
	followHelperState: mocks.followHelperState,
	followHelperNotices: mocks.followHelperNotices,
}));
vi.mock("#lib/api/error-toast.ts", () => ({
	showErrorToast: mocks.showErrorToast,
}));
vi.mock("#lib/platform/link-opener.ts", () => ({
	openExternalLink: mocks.openExternalLink,
}));

const STOPPED =
	"Fast Mode stopped because Open Grind’s server failed its security check.";
const OUTDATED = "Update Open Grind to keep Fast Mode notifications.";
const DAMAGED = "Fast Mode stopped working. Set it up again.";
const GUIDE = "https://opengrind.org/guides/notifications#ios";

const rows: [HelperState, string | null, string | null][] = [
	["notInstalled", "Needs the Open Grind Notifications app", null],
	["unavailable", "Not available in this build", null],
	["notApplicable", "Not available in this build", null],
	[
		"off",
		"Get instant notifications through Open Grind Notifications",
		"Turn on",
	],
	["pairing", "Waiting for Open Grind Notifications", "Cancel"],
	["paired", "Delivered by Open Grind Notifications", "Turn off"],
	["pairAgain", null, "Pair again"],
	["missing", "Open Grind Notifications isn’t installed", "Turn off"],
	["stopped", STOPPED, "Turn on again"],
	["outdated", OUTDATED, "Turn on again"],
	["damaged", DAMAGED, "Turn on again"],
];

const commands = [
	["off", "Turn on", mocks.turnOnHelper],
	["pairing", "Cancel", mocks.cancelHelperPairing],
	["paired", "Turn off", mocks.turnOffHelper],
	["pairAgain", "Pair again", mocks.turnOnHelper],
	["missing", "Turn off", mocks.turnOffHelper],
	["stopped", "Turn on again", mocks.turnOnHelper],
	["outdated", "Turn on again", mocks.turnOnHelper],
	["damaged", "Turn on again", mocks.turnOnHelper],
] as const;

function shown(state: HelperState) {
	render(HelperFastModeSetting, { initialState: state });
	return screen.getByText("Fast Mode").closest("[data-slot=item]");
}

function publishState(state: HelperState): void {
	const handler = mocks.followHelperState.mock.lastCall?.[0];
	if (handler === undefined) throw new Error("Nothing follows the state");
	handler(state);
}

function busy(button: HTMLElement): boolean {
	return (
		button.matches(":disabled") &&
		button.getAttribute("aria-busy") === "true" &&
		within(button).queryByRole("status", { hidden: true }) !== null
	);
}

beforeEach(() => {
	vi.resetAllMocks();
	mocks.followHelperState.mockReturnValue(mocks.stopFollowingState);
	mocks.helperState.mockResolvedValue("off");
});

afterEach(cleanup);

describe("the helper Fast Mode row", () => {
	it.each(rows)("shows %s", (state, description, action) => {
		const row = shown(state);

		expect(row).not.toBeNull();
		if (description !== null)
			expect(
				within(row as HTMLElement).getByText(description),
			).toBeTruthy();
		const buttons = screen.queryAllByRole("button");
		expect(buttons.map((button) => button.textContent.trim())).toEqual(
			action === null ? [] : [action],
		);
	});

	it("says nothing more than its name and action when pairing must start again", () => {
		shown("pairAgain");

		expect(
			document.querySelector("[data-slot=item-description]"),
		).toBeNull();
	});

	it("spins beside Cancel while it waits for the helper", () => {
		shown("pairing");

		const cancel = screen.getByRole("button", { name: "Cancel" });
		expect(screen.getAllByRole("status", { hidden: true })).toHaveLength(1);
		expect(
			within(cancel).queryByRole("status", { hidden: true }),
		).toBeNull();
		expect(cancel.matches(":disabled")).toBe(false);
	});

	it.each([
		"off",
		"paired",
		"pairAgain",
		"missing",
		"stopped",
		"outdated",
		"damaged",
	] as const)("shows no spinner in %s", (state) => {
		shown(state);

		expect(screen.queryByRole("status", { hidden: true })).toBeNull();
	});

	it("links the notifications guide while the helper isn’t installed", async () => {
		shown("notInstalled");

		const link = screen.getByRole("link", { name: "Learn more" });
		expect(link.getAttribute("href")).toBe(GUIDE);
		await fireEvent.click(link);
		expect(mocks.openExternalLink).toHaveBeenCalledExactlyOnceWith(GUIDE);
	});

	it.each([
		"unavailable",
		"off",
		"paired",
		"missing",
		"stopped",
		"outdated",
	] as const)("links no guide in %s", (state) => {
		shown(state);

		expect(screen.queryByRole("link")).toBeNull();
	});
});

describe("the helper Fast Mode actions", () => {
	it.each(commands)(
		"runs the right command from %s’s %s button and shows the state it answers",
		async (state, label, command) => {
			command.mockResolvedValue("pairing");
			shown(state);

			await fireEvent.click(screen.getByRole("button", { name: label }));

			await screen.findByText("Waiting for Open Grind Notifications");
			expect(command).toHaveBeenCalledOnce();
			for (const other of [
				mocks.turnOnHelper,
				mocks.cancelHelperPairing,
				mocks.turnOffHelper,
			].filter((candidate) => candidate !== command))
				expect(other).not.toHaveBeenCalled();
		},
	);

	it.each([
		["stopped", STOPPED],
		["outdated", OUTDATED],
		["damaged", DAMAGED],
	] as const)(
		"keeps %s’s reason and button when Turn on again finds the helper isn’t installed",
		async (state, reason) => {
			mocks.turnOnHelper.mockResolvedValue(state);
			shown(state);
			const button = screen.getByRole("button", {
				name: "Turn on again",
			});

			await fireEvent.click(button);

			await waitFor(() => expect(busy(button)).toBe(false));
			expect(mocks.turnOnHelper).toHaveBeenCalledOnce();
			expect(screen.getByText(reason)).toBeTruthy();
			expect(
				screen.getByRole("button", { name: "Turn on again" }),
			).toBeTruthy();
			expect(mocks.showErrorToast).not.toHaveBeenCalled();
		},
	);

	it("shows that the helper is missing when Pair again finds it isn’t installed", async () => {
		mocks.turnOnHelper.mockResolvedValue("missing");
		shown("pairAgain");

		await fireEvent.click(
			screen.getByRole("button", { name: "Pair again" }),
		);

		await screen.findByText("Open Grind Notifications isn’t installed");
		expect(screen.getByRole("button", { name: "Turn off" })).toBeTruthy();
		expect(screen.queryByRole("button", { name: "Pair again" })).toBeNull();
		expect(mocks.showErrorToast).not.toHaveBeenCalled();
	});

	it("spins on the button and locks it while the command runs", async () => {
		const turningOn = Promise.withResolvers<HelperState>();
		mocks.turnOnHelper.mockReturnValue(turningOn.promise);
		shown("off");
		const turnOn = screen.getByRole("button", { name: "Turn on" });

		await fireEvent.click(turnOn);
		await waitFor(() => expect(busy(turnOn)).toBe(true));
		await fireEvent.click(turnOn);

		expect(mocks.turnOnHelper).toHaveBeenCalledOnce();
		turningOn.resolve("paired");
		const turnOff = await screen.findByRole("button", { name: "Turn off" });
		expect(busy(turnOff)).toBe(false);
		expect(screen.queryByRole("status", { hidden: true })).toBeNull();
	});

	it("keeps the running command busy when a state arrives before it answers", async () => {
		const turningOff = Promise.withResolvers<HelperState>();
		mocks.turnOffHelper.mockReturnValue(turningOff.promise);
		shown("paired");

		await fireEvent.click(screen.getByRole("button", { name: "Turn off" }));
		publishState("off");

		await screen.findByText(
			"Get instant notifications through Open Grind Notifications",
		);
		expect(busy(screen.getByRole("button", { name: "Turn off" }))).toBe(
			true,
		);
		expect(screen.queryByRole("button", { name: "Turn on" })).toBeNull();
		turningOff.resolve("off");
		const turnOn = await screen.findByRole("button", { name: "Turn on" });
		expect(busy(turnOn)).toBe(false);
	});

	it("swaps the waiting spinner for the button’s own while Cancel runs", async () => {
		const cancelling = Promise.withResolvers<HelperState>();
		mocks.cancelHelperPairing.mockReturnValue(cancelling.promise);
		shown("pairing");
		const cancel = screen.getByRole("button", { name: "Cancel" });

		await fireEvent.click(cancel);

		await waitFor(() => expect(busy(cancel)).toBe(true));
		expect(screen.getAllByRole("status", { hidden: true })).toHaveLength(1);
		cancelling.resolve("off");
		await screen.findByRole("button", { name: "Turn on" });
	});

	it.each([
		["off", "Turn on"],
		["pairAgain", "Pair again"],
		["stopped", "Turn on again"],
		["outdated", "Turn on again"],
		["damaged", "Turn on again"],
	] as const)(
		"says Fast Mode couldn’t turn on when %s’s %s fails and reads the state again",
		async (state, label) => {
			const failure = { kind: "Push", message: { reason: "failed" } };
			mocks.turnOnHelper.mockRejectedValue(failure);
			mocks.helperState.mockResolvedValue("pairing");
			shown(state);

			await fireEvent.click(screen.getByRole("button", { name: label }));

			await screen.findByText("Waiting for Open Grind Notifications");
			expect(mocks.showErrorToast).toHaveBeenCalledExactlyOnceWith({
				label: failureLabels.enableFastMode,
				error: failure,
			});
			expect(mocks.helperState).toHaveBeenCalledOnce();
		},
	);

	it.each([
		["pairing", "Cancel", mocks.cancelHelperPairing],
		["paired", "Turn off", mocks.turnOffHelper],
		["missing", "Turn off", mocks.turnOffHelper],
	] as const)(
		"shows the generic failure when %s’s %s fails",
		async (state, label, command) => {
			const failure = { kind: "NotSignedIn" };
			command.mockRejectedValue(failure);
			mocks.helperState.mockResolvedValue(state);
			shown(state);
			const button = screen.getByRole("button", { name: label });

			await fireEvent.click(button);

			await waitFor(() =>
				expect(mocks.showErrorToast).toHaveBeenCalledExactlyOnceWith({
					label: undefined,
					error: failure,
				}),
			);
			await waitFor(() => expect(busy(button)).toBe(false));
			expect(button.matches(":disabled")).toBe(false);
		},
	);

	it("keeps the shown state when reading it again fails too", async () => {
		mocks.turnOffHelper.mockRejectedValue(new Error("gone"));
		mocks.helperState.mockRejectedValue(new Error("gone"));
		shown("paired");
		const turnOff = screen.getByRole("button", { name: "Turn off" });

		await fireEvent.click(turnOff);

		await waitFor(() => expect(turnOff.matches(":disabled")).toBe(false));
		expect(
			screen.getByText("Delivered by Open Grind Notifications"),
		).toBeTruthy();
	});
});

describe("the helper events", () => {
	it("follows each state Rust publishes", async () => {
		shown("off");

		publishState("pairing");
		await screen.findByRole("button", { name: "Cancel" });
		publishState("paired");
		await screen.findByRole("button", { name: "Turn off" });
		publishState("missing");
		await screen.findByText("Open Grind Notifications isn’t installed");
		publishState("paired");
		await screen.findByText("Delivered by Open Grind Notifications");
		publishState("stopped");

		expect(await screen.findByText(STOPPED)).toBeTruthy();
		expect(
			screen.getByRole("button", { name: "Turn on again" }),
		).toBeTruthy();
		publishState("outdated");

		expect(await screen.findByText(OUTDATED)).toBeTruthy();
		expect(screen.queryByText(STOPPED)).toBeNull();
		publishState("damaged");

		expect(await screen.findByText(DAMAGED)).toBeTruthy();
		expect(screen.queryByText(OUTDATED)).toBeNull();
		expect(
			screen.getByRole("button", { name: "Turn on again" }),
		).toBeTruthy();
	});

	it("leaves the stopped, outdated, damaged and missing toasts to the app-wide watch", () => {
		shown("paired");

		expect(mocks.followHelperNotices).not.toHaveBeenCalled();
	});

	it("stops following the state once it leaves", () => {
		shown("off");

		cleanup();

		expect(mocks.stopFollowingState).toHaveBeenCalledOnce();
	});
});

describe("the helper Fast Mode copy", () => {
	afterEach(() => setLocale({ locale: SOURCE_LOCALE }));

	it.each(rows.filter(([, description]) => description !== null))(
		"follows the active locale in %s",
		async (state) => {
			const row = shown(state) as HTMLElement;
			const texts = [
				...row.querySelectorAll(
					"[data-slot=item-title], [data-slot=item-description], a, button",
				),
			];

			await setLocale({ locale: "en-XA" });

			for (const element of texts)
				expect(element.textContent.trim()).toMatch(PSEUDO_MESSAGE);
		},
	);
});

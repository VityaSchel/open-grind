// @vitest-environment jsdom

import { encode } from "@msgpack/msgpack";
import {
	afterEach,
	beforeAll,
	beforeEach,
	describe,
	expect,
	it,
	vi,
} from "vitest";

import { PSEUDO_MESSAGE } from "#lib/i18n/fixtures/pseudo-message.ts";
import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import {
	installedBy,
	toastsFake,
	updateApiFake,
} from "#lib/updates/updates-test-helpers.ts";
import type { Capability } from "#lib/updates/types.ts";

const FOREIGN_SIGNER = {
	state: "unsupported",
	detail: { reason: "foreignSigner" },
} satisfies Capability;
const FDROID_BUILD = installedBy("org.fdroid.fdroid");
const UNDETERMINED = {
	state: "unsupported",
	detail: { reason: "undetermined" },
} satisfies Capability;

const fake = updateApiFake();
const toasts = toastsFake();
const { updateSettings } = vi.hoisted(() => ({
	updateSettings: {
		getUpdateCapability: vi.fn<() => Promise<Capability>>(),
		getUpdateSettings: vi.fn(),
		setAutomaticUpdateChecks: vi.fn(),
	},
}));

vi.mock("#lib/app-data/index.ts", () => ({
	existsAppDataFile: () => Promise.resolve(true),
	readAppDataFile: () => Promise.resolve(encode({})),
	removeAppDataFile: () => Promise.resolve(),
	writeAppDataFileAtomic: () => Promise.resolve(),
}));
vi.mock("#lib/api/error-toast.ts", () => ({ showErrorToast: vi.fn() }));
vi.mock("#lib/updates/index.ts", async () => ({
	...(await import("#lib/updates/types.ts")),
	...(await import("#lib/updates/components.ts")),
	...fake.api,
	...updateSettings,
}));
vi.mock("#lib/updates/toasts.ts", () => toasts);

let testing: typeof import("@testing-library/svelte");

async function opened(capability: Capability) {
	updateSettings.getUpdateCapability.mockResolvedValue(capability);
	testing = await import("@testing-library/svelte");
	const { hydrateUpdateCapability } =
		await import("#lib/updates/capability.svelte.ts");
	await hydrateUpdateCapability();
	const { default: UpdatesPage } = await import("./+page.svelte");
	testing.render(UpdatesPage);
	return testing.screen;
}

beforeAll(async () => {
	await import("@testing-library/svelte");
	await import("./+page.svelte");
}, 90_000);

beforeEach(() => {
	vi.resetModules();
	vi.clearAllMocks();
	fake.reset();
	runningOn("android");
	updateSettings.getUpdateSettings.mockResolvedValue({ autoCheck: false });
});

afterEach(() => {
	testing.cleanup();
	resetPlatform();
});

describe("the Updates settings on Android", () => {
	it("offers Google OAuth app updates on a store build signed by Open Grind", async () => {
		const screen = await opened(FDROID_BUILD);

		expect(
			screen.getByRole("switch", {
				name: /^Check add-on updates automatically/,
			}),
		).toBeTruthy();
		expect(
			screen.getByRole("button", { name: "Check for updates" }),
		).toBeTruthy();
		expect(screen.queryAllByRole("heading")).toEqual([]);
	}, 60_000);

	it("says why Open Grind can’t update itself apart from the add-on switch", async () => {
		const screen = await opened(UNDETERMINED);

		const note = screen.getByText(
			"Open Grind can’t tell whether it may update itself",
		);
		const description = screen.getByText(
			/^Periodically ask git\.opengrind\.org/,
		);
		const field = screen
			.getByRole("switch", {
				name: /^Check add-on updates automatically/,
			})
			.closest("label");

		expect(field?.contains(description)).toBe(true);
		expect(field?.contains(note)).toBe(false);
	}, 60_000);

	it("shows the saved automatic checks value on the first frame when opened again", async () => {
		updateSettings.getUpdateSettings.mockResolvedValue({ autoCheck: true });
		const automaticChecks = () =>
			testing.screen.getByRole("switch", {
				name: /^Check add-on updates automatically/,
			});

		await opened(FDROID_BUILD);
		await testing.waitFor(() => {
			expect(automaticChecks().getAttribute("aria-checked")).toBe("true");
		});
		testing.cleanup();

		const { default: UpdatesPage } = await import("./+page.svelte");
		testing.render(UpdatesPage);

		expect(automaticChecks().getAttribute("aria-checked")).toBe("true");
		expect(updateSettings.getUpdateSettings).toHaveBeenCalledOnce();
	}, 60_000);

	it("stays empty on a build someone else signed", async () => {
		const screen = await opened(FOREIGN_SIGNER);

		expect(screen.queryByRole("switch")).toBeNull();
		expect(
			screen.queryByRole("button", { name: "Check for updates" }),
		).toBeNull();
		expect(screen.queryByText(/updates automatically/)).toBeNull();
		expect(updateSettings.getUpdateSettings).not.toHaveBeenCalled();
	}, 60_000);
});

describe("the Updates settings in another language", () => {
	it("follow the active locale", async () => {
		updateSettings.setAutomaticUpdateChecks.mockRejectedValueOnce(
			new Error("read-only"),
		);
		const screen = await opened(FDROID_BUILD);
		const automaticChecks = screen.getByRole<HTMLButtonElement>("switch", {
			name: /^Check add-on updates automatically/,
		});
		await testing.waitFor(() => {
			expect(automaticChecks.disabled).toBe(false);
		});
		const copy = [
			screen.getByText("Check add-on updates automatically"),
			screen.getByText(/^Periodically ask git\.opengrind\.org/),
			screen.getByRole("button", { name: "Check for updates" }),
		];
		const { setLocale } = await import("#lib/i18n/index.ts");
		const { showErrorToast } = await import("#lib/api/error-toast.ts");

		await setLocale({ locale: "en-XA" });
		automaticChecks.click();

		for (const element of copy) {
			expect(element.textContent.trim()).toMatch(PSEUDO_MESSAGE);
		}
		await testing.waitFor(() => {
			expect(showErrorToast).toHaveBeenCalledExactlyOnceWith({
				label: expect.stringMatching(PSEUDO_MESSAGE),
				error: new Error("read-only"),
			});
		});
	}, 60_000);
});

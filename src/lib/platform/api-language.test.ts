import { beforeEach, expect, it, vi } from "vitest";

const callMethodMock = vi.hoisted(() => vi.fn());
vi.mock("#lib/api/methods.ts", () => ({ callMethod: callMethodMock }));

import { publishApiLanguage } from "./api-language";
import { NATIVE_READ_TIMEOUT_MS } from "./regional-settings";

beforeEach(() => vi.resetAllMocks());

it.each([
	["en", "en", "US"],
	["fr", "fr", "FR"],
	["pt-BR", "pt", "BR"],
	["zh-Hans", "zh", "CN"],
	["zh-Hant", "zh", "TW"],
	["es-419", "es", "MX"],
	["en-XA", "en", "US"],
])("asks Grindr for %s as %s-%s", async (catalog, language, region) => {
	await publishApiLanguage(catalog);
	expect(callMethodMock).toHaveBeenCalledExactlyOnceWith("set_api_language", {
		language,
		region,
	});
});

it("leaves the app usable when the language cannot be set", async () => {
	vi.spyOn(console, "error").mockImplementation(() => {});
	callMethodMock.mockRejectedValue(new Error("offline"));
	await expect(publishApiLanguage("fr")).resolves.toBeUndefined();
});

it("does not hold up the interface language when nothing answers", async () => {
	vi.useFakeTimers();
	vi.spyOn(console, "error").mockImplementation(() => {});
	callMethodMock.mockReturnValue(new Promise(() => {}));
	const published = publishApiLanguage("fr");
	await vi.advanceTimersByTimeAsync(NATIVE_READ_TIMEOUT_MS);
	await expect(published).resolves.toBeUndefined();
	vi.useRealTimers();
});

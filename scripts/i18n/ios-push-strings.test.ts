import { readFileSync } from "node:fs";
import path from "node:path";

import { describe, expect, it } from "vitest";

import {
	checkIosPushManifest,
	IOS_PUSH_MANIFEST,
	localizableStringsFileOf,
	NSE_STRINGS,
	renderLocalizableStrings,
	renderNseStrings,
	renderPushTexts,
} from "./ios-push-strings";
import { sourceFile } from "./locale-files";
import { collectMessages } from "./source-messages";

const ROOT = path.join(import.meta.dirname, "../..");

describe("checkIosPushManifest", () => {
	const { messages } = collectMessages([
		sourceFile({
			fallback: "New notification",
			named: "{{name}} sent you a message",
		}),
	]);
	const check = (manifest: unknown) =>
		checkIosPushManifest({ text: JSON.stringify(manifest), messages });

	it("accepts payload keys and the extension's own snake_case names", () => {
		const { manifest, errors } = check({
			PUSH_FALLBACK: "ns.fallback",
			push_someone: "ns.fallback",
		});

		expect(errors).toEqual([]);
		expect([...manifest]).toEqual([
			["PUSH_FALLBACK", "ns.fallback"],
			["push_someone", "ns.fallback"],
		]);
	});

	it("rejects a name in neither case", () => {
		const { manifest, errors } = check({ PushFallback: "ns.fallback" });

		expect(manifest.size).toBe(0);
		expect(errors).toEqual([
			"ios-push-strings.json: PushFallback: is not a push string name; use PUSH_KEY_CASE for keys the push payload names and snake_case for the extension's own texts",
		]);
	});

	it("rejects a message with placeholders, which a notification cannot fill", () => {
		const { manifest, errors } = check({ push_named: "ns.named" });

		expect(manifest.size).toBe(0);
		expect(errors).toEqual([
			"ios-push-strings.json: push_named: ns.named has {{name}}, which an iOS notification cannot fill; map a message without placeholders",
		]);
	});
});

describe("renderPushTexts", () => {
	const manifest = new Map([
		["push_someone", "common.someone"],
		["PUSH_FALLBACK", "common.newNotification"],
	]);
	const english = new Map([
		["common.someone", "Someone"],
		["common.newNotification", "New notification"],
	]);

	it("sorts by name and falls back to English for an untranslated text", () => {
		expect(
			renderPushTexts({
				manifest,
				texts: new Map([["common.someone", "Jemand"]]),
				english,
			}),
		).toEqual({
			PUSH_FALLBACK: "New notification",
			push_someone: "Jemand",
		});
	});
});

describe("renderLocalizableStrings", () => {
	it("writes one escaped line per text", () => {
		expect(
			renderLocalizableStrings({
				PUSH_FALLBACK: 'Say "hi"\\\nthere',
				push_someone: "Someone",
			}),
		).toBe(
			'"PUSH_FALLBACK" = "Say \\"hi\\"\\\\\\nthere";\n"push_someone" = "Someone";\n',
		);
	});
});

describe("renderNseStrings", () => {
	it("nests every catalog under its locale", () => {
		expect(
			JSON.parse(renderNseStrings({ en: { push_someone: "Someone" } })),
		).toEqual({ catalogs: { en: { push_someone: "Someone" } } });
	});
});

describe("the committed iOS push strings", () => {
	const manifest = JSON.parse(
		readFileSync(path.join(ROOT, IOS_PUSH_MANIFEST), "utf8"),
	) as Record<string, string>;

	it("give the extension and the app bundle every name the manifest maps", () => {
		const extension = JSON.parse(
			readFileSync(path.join(ROOT, NSE_STRINGS), "utf8"),
		) as { catalogs: Record<string, Record<string, string>> };
		const bundle = readFileSync(
			path.join(ROOT, localizableStringsFileOf("en")),
			"utf8",
		);

		for (const name of Object.keys(manifest)) {
			expect(extension.catalogs.en?.[name]).toBeTruthy();
			expect(bundle).toContain(`"${name}" = "`);
		}
	});
});

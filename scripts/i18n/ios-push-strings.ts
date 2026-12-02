import { escapeStrings, IOS_LOCALIZATIONS } from "./ios-strings";
import {
	checkNativeManifest,
	type NativeManifestCheck,
} from "./native-manifest";
import type { Message } from "./source-messages";

export type IosPushManifest = ReadonlyMap<string, string>;

export type IosPushTexts = Record<string, string>;

export const IOS_PUSH_MANIFEST = "src/lib/i18n/ios-push-strings.json";

export const NSE_STRINGS = "src-tauri/crates/og-nse/src/strings.json";

const MANIFEST = "ios-push-strings.json";

const STRING_NAME = /^(?:[A-Z][A-Z0-9_]*|[a-z][a-z0-9_]*)$/;

export const localizableStringsFileOf = (locale: string) =>
	`${IOS_LOCALIZATIONS}/${locale}.lproj/Localizable.strings`;

export function checkIosPushManifest({
	text,
	messages,
}: {
	text: string;
	messages: readonly Message[];
}): NativeManifestCheck {
	const check = checkNativeManifest({
		text,
		messages,
		target: {
			file: MANIFEST,
			names: "push string names",
			example: '"push_someone": "common.someone"',
			shows: "an iOS notification",
			nameProblem: (name) =>
				STRING_NAME.test(name)
					? undefined
					: "is not a push string name; use PUSH_KEY_CASE for keys the push payload names and snake_case for the extension's own texts",
		},
	});
	const byKey = new Map(messages.map((message) => [message.key, message]));
	for (const [name, key] of [...check.manifest]) {
		const params = byKey.get(key)?.params ?? [];
		if (params.length === 0) continue;
		check.manifest.delete(name);
		check.errors.push(
			`${MANIFEST}: ${name}: ${key} has {{${params.join("}}, {{")}}}, which an iOS notification cannot fill; map a message without placeholders`,
		);
	}
	return check;
}

export function renderPushTexts({
	manifest,
	texts,
	english,
}: {
	manifest: IosPushManifest;
	texts: ReadonlyMap<string, string>;
	english: ReadonlyMap<string, string>;
}): IosPushTexts {
	return Object.fromEntries(
		[...manifest]
			.sort(([a], [b]) => (a < b ? -1 : 1))
			.map(([name, key]) => [
				name,
				texts.get(key) || english.get(key) || "",
			]),
	);
}

export function renderLocalizableStrings(texts: IosPushTexts): string {
	return Object.entries(texts)
		.map(([name, text]) => `"${name}" = "${escapeStrings(text)}";\n`)
		.join("");
}

export function renderNseStrings(
	catalogs: Readonly<Record<string, IosPushTexts>>,
): string {
	return `${JSON.stringify({ catalogs }, null, "\t")}\n`;
}

import { callMethod } from "#lib/api/methods.ts";
import { isPseudoLocale } from "#lib/i18n/pseudo.ts";
import { SOURCE_LOCALE } from "#lib/i18n/syntax.ts";
import { withDeadline } from "#lib/util/deadline.ts";
import { NATIVE_READ_TIMEOUT_MS } from "./regional-settings";

const LATIN_AMERICA = "419";

// Grindr expects the tag a phone sends, which always names a country
function phoneLanguage(catalog: string): { language: string; region: string } {
	const tag = isPseudoLocale(catalog) ? SOURCE_LOCALE : catalog;
	const { language, region = "US" } = new Intl.Locale(tag).maximize();
	return { language, region: region === LATIN_AMERICA ? "MX" : region };
}

export async function publishApiLanguage(catalog: string): Promise<void> {
	try {
		await withDeadline({
			work: () => callMethod("set_api_language", phoneLanguage(catalog)),
			ms: NATIVE_READ_TIMEOUT_MS,
		});
	} catch (error) {
		console.error("Failed to set the language of requests", error);
	}
}

import {
	type LanguageName,
	languageName,
	languageNamesOf,
} from "./language-names";
import { getCatalogLocale } from "./locale-state.svelte";
import { shippedFiles } from "./shipped-files";
import { parseLocalePath, SOURCE_LOCALE } from "./syntax";

export const listedLanguages: readonly LanguageName[] = languageNamesOf([
	SOURCE_LOCALE,
	...Object.keys(shippedFiles).map((path) => parseLocalePath(path).locale),
]);

export function getListedLanguage(): LanguageName {
	const catalog = getCatalogLocale();
	return (
		listedLanguages.find((name) => name.catalog === catalog) ??
		languageName(SOURCE_LOCALE)
	);
}

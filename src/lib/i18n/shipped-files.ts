import type { CatalogJson } from "./catalog-files";

export const shippedFiles = import.meta.glob<CatalogJson>(
	[
		"./locales/fr/*.json",
		"./locales/ru/*.json",
	],
	{ import: "default" },
);

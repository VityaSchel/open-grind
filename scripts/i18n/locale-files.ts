import { readFileSync } from "node:fs";
import path from "node:path";

import { parseLocalePath } from "../../src/lib/i18n/syntax";
import { posixGlob } from "../lib/posix-glob";
import type { SourceFile } from "./source-messages";

const I18N = path.join(import.meta.dirname, "../../src/lib/i18n");

export const LOCALES = path.join(I18N, "locales");

export const FIXTURES = path.join(I18N, "fixtures");

export const SHIPPED = path.join(I18N, "shipped.json");

export const ENGLISH_ALLOWED = path.join(I18N, "english-allowed.json");

export const sourceFile = (json: unknown): SourceFile => ({
	namespace: "ns",
	text: JSON.stringify(json),
});

export function readLocaleFiles(directory: string): Map<string, SourceFile[]> {
	const files = posixGlob("*/*.json", { cwd: directory }).map((relative) => ({
		...parseLocalePath(relative),
		text: readFileSync(path.join(directory, relative), "utf8"),
	}));
	return Map.groupBy(files, ({ locale }) => locale);
}

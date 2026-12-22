import { SOURCE_LOCALE } from "../../src/lib/i18n/syntax";
import { isRecord } from "./source-messages";

export type NativeFile = { file: string; text: string };

export type FilesDrift = {
	errors: string[];
	warnings: string[];
	writes: NativeFile[];
	deletes: string[];
};

export type NativeCatalogs = {
	matching?: unknown;
	catalogs: Readonly<Record<string, Readonly<Record<string, string>>>>;
};

export type CatalogDrift = {
	errors: string[];
	warnings: string[];
	write: string | undefined;
};

const sameJson = (a: unknown, b: unknown) =>
	JSON.stringify(a) === JSON.stringify(b);

export const renderJson = (value: unknown) =>
	`${JSON.stringify(value, null, "\t")}\n`;

export function filesDrift({
	reader,
	english,
	translated,
	existing,
	release,
}: {
	reader: string;
	english: readonly NativeFile[];
	translated: readonly NativeFile[];
	existing: ReadonlyMap<string, string>;
	release: boolean;
}): FilesDrift {
	const drift: FilesDrift = {
		errors: [],
		warnings: [],
		writes: [],
		deletes: [],
	};
	const outputs = [...english, ...translated];
	for (const output of outputs) {
		const current = existing.get(output.file);
		if (current === output.text) continue;
		drift.writes.push(output);
		if (current === undefined) {
			drift.errors.push(`${output.file} is missing.`);
		} else if (english.includes(output) || release) {
			drift.errors.push(`${output.file} is out of date.`);
		} else {
			drift.warnings.push(
				`${output.file}: is out of date, so ${reader} shows older text; run \`bun run gen:i18n\` and commit the result before a release`,
			);
		}
	}
	const owned = new Set(outputs.map(({ file }) => file));
	for (const file of [...existing.keys()].sort()) {
		if (owned.has(file)) continue;
		drift.deletes.push(file);
		drift.errors.push(
			`${file} is for a language that shipped.json doesn’t list.`,
		);
	}
	return drift;
}

function previousStrings(
	text: string,
): { matching: unknown; catalogs: Record<string, unknown> } | undefined {
	let json: unknown;
	try {
		json = JSON.parse(text);
	} catch {
		return undefined;
	}
	if (!isRecord(json) || !isRecord(json.catalogs)) return undefined;
	return { matching: json.matching, catalogs: json.catalogs };
}

export function catalogDrift({
	file,
	reader,
	rendered,
	existing,
	release,
}: {
	file: string;
	reader: string;
	rendered: NativeCatalogs;
	existing: string | undefined;
	release: boolean;
}): CatalogDrift {
	const text = renderJson(rendered);
	const drift: CatalogDrift = { errors: [], warnings: [], write: undefined };
	if (existing === text) return drift;
	drift.write = text;
	if (existing === undefined) {
		drift.errors.push(`${file} is missing.`);
		return drift;
	}
	const previous = previousStrings(existing);
	const outOfDate = `${file} is out of date.`;
	if (previous === undefined) {
		drift.errors.push(outOfDate);
		return drift;
	}
	if (
		!sameJson(previous.matching, rendered.matching) ||
		!sameJson(
			previous.catalogs[SOURCE_LOCALE],
			rendered.catalogs[SOURCE_LOCALE],
		)
	) {
		drift.errors.push(outOfDate);
	}
	for (const [locale, texts] of Object.entries(rendered.catalogs)) {
		if (locale === SOURCE_LOCALE) continue;
		const before = previous.catalogs[locale];
		if (before === undefined) {
			drift.errors.push(`${file}: ${locale} is missing.`);
		} else if (sameJson(before, texts)) {
			continue;
		} else if (release) {
			drift.errors.push(`${file}: ${locale} is out of date.`);
		} else {
			drift.warnings.push(
				`${file}: ${locale} is out of date, so ${reader} shows older text; run \`bun run gen:i18n\` and commit the result before a release`,
			);
		}
	}
	for (const locale of Object.keys(previous.catalogs).sort()) {
		if (locale in rendered.catalogs) continue;
		drift.errors.push(
			`${file}: ${locale} is for a language that shipped.json doesn’t list.`,
		);
	}
	if (drift.errors.length === 0 && drift.warnings.length === 0) {
		drift.errors.push(outOfDate);
	}
	return drift;
}

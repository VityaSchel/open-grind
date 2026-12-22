import { describe, expect, it } from "vitest";

import {
	catalogDrift,
	filesDrift,
	type NativeCatalogs,
	renderJson,
} from "./native-drift";

const FILE = "src-tauri/strings.json";

describe("filesDrift", () => {
	const english = { file: "values/strings.xml", text: "en" };
	const german = { file: "values-de/strings.xml", text: "de" };
	const current = { [english.file]: "en", [german.file]: "de" };
	const drift = ({
		existing,
		release = false,
	}: {
		existing: Record<string, string>;
		release?: boolean;
	}) =>
		filesDrift({
			reader: "Android",
			english: [english],
			translated: [german],
			existing: new Map(Object.entries(existing)),
			release,
		});
	const nothing = { errors: [], warnings: [], writes: [], deletes: [] };

	it("reports nothing when every file is current", () => {
		expect(drift({ existing: current })).toEqual(nothing);
		expect(drift({ existing: current, release: true })).toEqual(nothing);
	});

	it("fails on an out-of-date English file", () => {
		expect(
			drift({ existing: { ...current, [english.file]: "old" } }),
		).toEqual({
			...nothing,
			errors: ["values/strings.xml is out of date."],
			writes: [english],
		});
	});

	it("fails on a missing English file", () => {
		expect(drift({ existing: { [german.file]: "de" } })).toEqual({
			...nothing,
			errors: ["values/strings.xml is missing."],
			writes: [english],
		});
	});

	it("only warns about an out-of-date translated file", () => {
		expect(
			drift({ existing: { ...current, [german.file]: "old" } }),
		).toEqual({
			...nothing,
			warnings: [
				"values-de/strings.xml: is out of date, so Android shows older text; run `bun run gen:i18n` and commit the result before a release",
			],
			writes: [german],
		});
	});

	it("fails on an out-of-date translated file in a release", () => {
		expect(
			drift({
				existing: { ...current, [german.file]: "old" },
				release: true,
			}),
		).toEqual({
			...nothing,
			errors: ["values-de/strings.xml is out of date."],
			writes: [german],
		});
	});

	it("fails on a shipped language without a file", () => {
		expect(drift({ existing: { [english.file]: "en" } })).toEqual({
			...nothing,
			errors: ["values-de/strings.xml is missing."],
			writes: [german],
		});
	});

	it("deletes and fails on a file of a language that is not shipped", () => {
		expect(
			drift({
				existing: {
					...current,
					"values-fr/strings.xml": "fr",
					"values-ar/strings.xml": "ar",
				},
			}),
		).toEqual({
			...nothing,
			errors: [
				"values-ar/strings.xml is for a language that shipped.json doesn’t list.",
				"values-fr/strings.xml is for a language that shipped.json doesn’t list.",
			],
			deletes: ["values-ar/strings.xml", "values-fr/strings.xml"],
		});
	});
});

describe("catalogDrift", () => {
	const current: NativeCatalogs = {
		matching: { aliases: { nb: "no" } },
		catalogs: {
			de: { location_quit: "Beenden" },
			en: { location_quit: "Quit" },
		},
	};
	const drift = ({
		existing,
		release = false,
	}: {
		existing: NativeCatalogs | string | undefined;
		release?: boolean;
	}) =>
		catalogDrift({
			file: FILE,
			reader: "the app",
			rendered: current,
			existing:
				typeof existing === "object" ? renderJson(existing) : existing,
			release,
		});
	const write = renderJson(current);
	const outOfDate = `${FILE} is out of date.`;

	it("reports nothing when the file is current", () => {
		expect(drift({ existing: current })).toEqual({
			errors: [],
			warnings: [],
			write: undefined,
		});
	});

	it("fails on a missing file", () => {
		expect(drift({ existing: undefined })).toEqual({
			errors: [`${FILE} is missing.`],
			warnings: [],
			write,
		});
	});

	it("fails on out-of-date English or matcher data", () => {
		const english = {
			...current,
			catalogs: { ...current.catalogs, en: { location_quit: "Exit" } },
		};
		const matching = { ...current, matching: { aliases: {} } };
		for (const existing of [english, matching, "not json"]) {
			expect(drift({ existing })).toEqual({
				errors: [outOfDate],
				warnings: [],
				write,
			});
		}
	});

	it("only warns about an out-of-date translation outside a release", () => {
		const existing = {
			...current,
			catalogs: { ...current.catalogs, de: { location_quit: "Alt" } },
		};
		expect(drift({ existing })).toEqual({
			errors: [],
			warnings: [
				`${FILE}: de is out of date, so the app shows older text; run \`bun run gen:i18n\` and commit the result before a release`,
			],
			write,
		});
		expect(drift({ existing, release: true })).toEqual({
			errors: [`${FILE}: de is out of date.`],
			warnings: [],
			write,
		});
	});

	it("fails on a missing shipped language and on one that is not shipped", () => {
		expect(
			drift({
				existing: {
					...current,
					catalogs: {
						en: current.catalogs.en ?? {},
						fr: { location_quit: "Quitter" },
					},
				},
			}).errors,
		).toEqual([
			`${FILE}: de is missing.`,
			`${FILE}: fr is for a language that shipped.json doesn’t list.`,
		]);
	});

	it("fails on a file that only differs in its formatting", () => {
		expect(drift({ existing: JSON.stringify(current) })).toEqual({
			errors: [outOfDate],
			warnings: [],
			write,
		});
	});
});

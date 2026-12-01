import { readFileSync } from "node:fs";
import path from "node:path";

import { describe, expect, it } from "vitest";

const ROOT = path.join(import.meta.dirname, "../..");

const read = (file: string) => readFileSync(path.join(ROOT, file), "utf8");

const NON_TEST_SECTION = /^\[(?:target\.'[^']+'\.)?(?:build-)?dependencies\]$/;

const directDependencies = (manifest: string) =>
	manifest
		.split(/^(?=\[)/m)
		.filter((section) => NON_TEST_SECTION.test(section.split("\n")[0]!))
		.flatMap((section) =>
			[...section.matchAll(/^([\w-]+) = (.*)$/gm)].map(
				([, name, value]) =>
					/\bpackage = "([^"]+)"/.exec(value!)?.[1] ?? name!,
			),
		);

const lockedDependencies = (lockfile: string) => {
	const dependencies = new Map<string, string[]>();
	for (const block of lockfile.split("[[package]]\n").slice(1)) {
		const name = /^name = "([^"]+)"$/m.exec(block)![1]!;
		dependencies.set(name, [
			...(dependencies.get(name) ?? []),
			...[...block.matchAll(/^ "([^" ]+)/gm)].map(([, it]) => it!),
		]);
	}
	return dependencies;
};

const reachable = ({
	from,
	dependencies,
}: {
	from: readonly string[];
	dependencies: ReadonlyMap<string, readonly string[]>;
}) => {
	const seen = new Set(from);
	for (const name of seen) {
		for (const next of dependencies.get(name) ?? []) seen.add(next);
	}
	return seen;
};

describe("generated.json", () => {
	const { entries } = JSON.parse(read("src/lib/credits/generated.json")) as {
		entries: { id: string; ecosystem: string; versions: string[] }[];
	};
	const shipped = reachable({
		from: directDependencies(read("src-tauri/Cargo.toml")),
		dependencies: lockedDependencies(read("src-tauri/Cargo.lock")),
	});

	it("credits no crate at a version unless the app depends on it outside its tests", () => {
		const unshipped = entries.filter(
			({ id, ecosystem, versions }) =>
				ecosystem === "rust" && versions.length > 0 && !shipped.has(id),
		);

		expect(shipped.size).toBeGreaterThan(400);
		expect(unshipped.map(({ id }) => id)).toEqual([]);
	});

	it("credits the vendored voice message encoder", () => {
		expect(
			entries.filter(({ id }) => id === "zvidlib-aac-encoder"),
		).toEqual([
			expect.objectContaining({
				ecosystem: "rust",
				spdx: "MIT",
				textHashes: [expect.any(String)],
			}),
		]);
	});
});

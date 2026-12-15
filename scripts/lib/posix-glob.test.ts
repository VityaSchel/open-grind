import path from "node:path";
import { expect, it } from "vitest";

import { posixGlob, toPosix } from "./posix-glob";

it("turns Windows paths into the forward slashes the repository uses", () => {
	expect(toPosix(String.raw`values\strings.xml`, path.win32.sep)).toBe(
		"values/strings.xml",
	);
	expect(toPosix("values/strings.xml", path.posix.sep)).toBe(
		"values/strings.xml",
	);
});

it("lists files in a fixed order", () => {
	expect(posixGlob("posix-*.ts", { cwd: import.meta.dirname })).toEqual([
		"posix-glob.test.ts",
		"posix-glob.ts",
	]);
});

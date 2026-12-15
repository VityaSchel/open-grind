import { globSync } from "node:fs";
import path from "node:path";

export const toPosix = (file: string, separator: string = path.sep) =>
	file.split(separator).join("/");

export const posixGlob = (pattern: string, { cwd }: { cwd: string }) =>
	globSync(pattern, { cwd })
		.map((file) => toPosix(file))
		.sort();

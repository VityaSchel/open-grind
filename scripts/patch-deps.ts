import { cp, mkdir, mkdtemp, readdir, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { $ } from "bun";

const CRATES = [
	{
		name: "http2",
		version: "0.4.21",
		sha256: "a6e23815f8ec982e1452e1d0fda921ec20a9187fb610ad003c90cc5abd65b2c4",
		keep: ["Cargo.toml", "LICENSE", "src"],
	},
	{
		name: "wry",
		version: "0.55.1",
		sha256: "186f9871daa55fd9c016578b810d149de58367113db7fb72b462d2323ce19514",
		keep: [
			"Cargo.toml",
			"LICENSE-APACHE",
			"LICENSE-MIT",
			"build.rs",
			"src",
		],
	},
	{
		name: "tauri-plugin-geolocation",
		version: "2.3.2",
		sha256: "0366e51823ad001ff1a47f116cd34ddfea3d94ebeb2309caf42e290dec27e0a6",
		keep: [
			"Cargo.toml",
			"LICENSE_APACHE-2.0",
			"LICENSE_MIT",
			"android",
			"api-iife.js",
			"build.rs",
			"ios",
			"permissions",
			"src",
		],
	},
	{
		name: "tauri-codegen",
		version: "2.6.3",
		sha256: "08279169ff42f8fc45a1dbc9dcae888893ba95288142e5880c59b93a26d2cfc5",
		keep: ["Cargo.toml", "LICENSE_MIT", "LICENSE_APACHE-2.0", "src"],
	},
	{
		name: "tauri-utils",
		version: "2.9.3",
		sha256: "3e176a18e67764923c4f1ce66f25ae4abe5f688384d5eb1a0fa6c77f3d90f887",
		keep: ["Cargo.toml", "LICENSE_APACHE-2.0", "LICENSE_MIT", "src"],
	},
	{
		name: "tauri-runtime",
		version: "2.11.3",
		sha256: "b0b4bc95aed361b0019067d189a1174a603d460d0f6c72606512d59fc9c12ec8",
		keep: [
			"Cargo.toml",
			"LICENSE_APACHE-2.0",
			"LICENSE_MIT",
			"build.rs",
			"src",
		],
	},
	{
		name: "tauri-runtime-wry",
		version: "2.11.4",
		sha256: "4e6fac707727b7a2f48e4ded90976324267371073edbb415ffb73bb0458d203f",
		keep: [
			"Cargo.toml",
			"LICENSE_APACHE-2.0",
			"LICENSE_MIT",
			"build.rs",
			"src",
		],
	},
	{
		name: "tauri",
		version: "2.11.6",
		sha256: "6fa5bacdb9bbad5954af3d1bd6cf6ae9192cab1b2e270f4a07f904610b9e85f4",
		keep: [
			"Cargo.toml",
			"LICENSE_APACHE-2.0",
			"LICENSE_MIT",
			"build.rs",
			"mobile",
			"permissions",
			"scripts",
			"src",
		],
	},
	{
		name: "tao",
		version: "0.35.2",
		sha256: "a33f7f9e486ade65fcf1e45c440f9236c904f5c1002cdc7fc6ae582777345ce4",
		keep: ["Cargo.toml", "LICENSE", "LICENSE.spdx", "src"],
	},
];

const BUILD_OUTPUT = [
	"/.build",
	"/.tauri",
	"/android/build",
	"/Package.resolved",
];

const DOWNLOAD_ATTEMPTS = 3;
const DOWNLOAD_TIMEOUT_MS = 60_000;

const repoRoot = `${import.meta.dir}/..`;
const patchesDir = `${repoRoot}/src-tauri/patches`;
const OUT_REL = "src-tauri/.patched";
const outDir = `${repoRoot}/${OUT_REL}`;

type Crate = (typeof CRATES)[number];

const patchOf = ({ name, version }: Crate) =>
	`${patchesDir}/${name}@${version}.patch`;

async function stampOf(crate: Crate) {
	return new Bun.CryptoHasher("sha256")
		.update(crate.sha256)
		.update(await Bun.file(patchOf(crate)).bytes())
		.digest("hex");
}

async function fetchCrate(url: string) {
	for (let attempt = 1; ; attempt++) {
		try {
			const response = await fetch(url, {
				signal: AbortSignal.timeout(DOWNLOAD_TIMEOUT_MS),
			});
			if (!response.ok) throw new Error(`HTTP ${response.status}`);
			return new Uint8Array(await response.arrayBuffer());
		} catch (error) {
			if (attempt === DOWNLOAD_ATTEMPTS)
				throw new Error(
					`${url}: ${attempt} attempts failed, last with ${error}`,
				);
			console.warn(
				`${url}: attempt ${attempt} failed with ${error}, retrying`,
			);
			await Bun.sleep(attempt * 5_000);
		}
	}
}

async function download({ name, version, sha256 }: Crate, into: string) {
	const crate = await fetchCrate(
		`https://static.crates.io/crates/${name}/${name}-${version}.crate`,
	);

	const digest = new Bun.CryptoHasher("sha256").update(crate).digest("hex");
	if (digest !== sha256)
		throw new Error(`${name}: expected sha256 ${sha256}, got ${digest}`);

	await Bun.write(`${into}/crate.tar.gz`, crate);
	await $`tar -xzf crate.tar.gz`.cwd(into);
	return `${into}/${name}-${version}`;
}

const copy = (from: string, to: string) => cp(from, to, { recursive: true });

async function inTemporaryFolder<T>(run: (folder: string) => Promise<T>) {
	const folder = await mkdtemp(path.join(tmpdir(), "patch-deps-"));
	try {
		return await run(folder);
	} finally {
		await rm(folder, { recursive: true, force: true });
	}
}

async function removeBuildOutput(folder: string) {
	for (const entry of await readdir(folder, { withFileTypes: true })) {
		const found = `${folder}/${entry.name}`;
		if (BUILD_OUTPUT.some((output) => found.endsWith(output)))
			await rm(found, { recursive: true });
		else if (entry.isDirectory()) await removeBuildOutput(found);
	}
}

async function pristine(crate: Crate, work: string) {
	const extracted = await download(crate, work);
	for (const entry of crate.keep)
		await copy(`${extracted}/${entry}`, `${work}/a/${entry}`);
	return `${work}/a`;
}

async function apply(crate: Crate) {
	const dest = `${outDir}/${crate.name}`;
	const stamp = await stampOf(crate);
	const current = await Bun.file(`${dest}/.stamp`)
		.text()
		.catch(() => null);
	if (current === stamp) return `${crate.name} up to date`;

	return inTemporaryFolder(async (work) => {
		const source = await pristine(crate, work);
		await rm(dest, { recursive: true, force: true });
		await mkdir(outDir, { recursive: true });
		await copy(source, dest);
		await $`git apply -p1 --directory=${`${OUT_REL}/${crate.name}`} ${patchOf(crate)}`.cwd(
			repoRoot,
		);
		await Bun.write(`${dest}/.stamp`, stamp);
		return `${crate.name} ${crate.version} patched`;
	});
}

async function rediff(crate: Crate) {
	return inTemporaryFolder(async (work) => {
		await pristine(crate, work);
		await copy(`${outDir}/${crate.name}`, `${work}/b`);
		await rm(`${work}/b/.stamp`, { force: true });
		await removeBuildOutput(work);
		const diff = await $`git diff --no-index --no-color --no-prefix a b`
			.cwd(work)
			.nothrow()
			.text();
		await Bun.write(patchOf(crate), diff);
		return `${crate.name}@${crate.version}.patch rewritten`;
	});
}

const rewrite = Bun.argv.includes("--diff");
const only = Bun.argv.find((a) => CRATES.some((c) => c.name === a));
const selected = only ? CRATES.filter((c) => c.name === only) : CRATES;

for (const crate of selected)
	console.log(rewrite ? await rediff(crate) : await apply(crate));

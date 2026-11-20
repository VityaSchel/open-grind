import { mkdir } from "node:fs/promises";
import { dirname, resolve } from "node:path";

import { $ } from "bun";

const CRATE = "og-nse";
const LIBRARY = "libog_nse.a";
const KEPT_VARIABLES = [
	"HOME",
	"PATH",
	"TMPDIR",
	"USER",
	"DEVELOPER_DIR",
	"IPHONEOS_DEPLOYMENT_TARGET",
];
const KEPT_PREFIXES = ["CARGO_", "RUST_", "RUSTUP_"];

type CargoProfile = { flags: string[]; directory: string };

const workspace = resolve(import.meta.dir, "../../src-tauri");

function rustTarget(platform: string | undefined): string {
	switch (platform) {
		case "iphoneos":
			return "aarch64-apple-ios";
		case "iphonesimulator":
			return "aarch64-apple-ios-sim";
		default:
			throw new Error(`${CRATE} has no Rust target for ${platform}`);
	}
}

function cargoProfile(configuration: string | undefined): CargoProfile {
	switch (configuration) {
		case "debug":
			return { flags: [], directory: "debug" };
		case "release":
			return { flags: ["--release"], directory: "release" };
		default:
			throw new Error(
				`${CRATE} has no Cargo profile for ${configuration}`,
			);
	}
}

function cargoEnvironment(): Record<string, string> {
	return Object.fromEntries(
		Object.entries(Bun.env).filter(
			(entry): entry is [string, string] =>
				entry[1] !== undefined &&
				(KEPT_VARIABLES.includes(entry[0]) ||
					KEPT_PREFIXES.some((prefix) =>
						entry[0].startsWith(prefix),
					)),
		),
	);
}

const destination = Bun.env.SCRIPT_OUTPUT_FILE_0;
if (!destination) {
	throw new Error("run this from the NotificationService build phase");
}
const target = rustTarget(Bun.env.PLATFORM_NAME);
const profile = cargoProfile(Bun.env.CONFIGURATION);

await $`cargo build --locked --package ${CRATE} --target ${target} ${profile.flags}`
	.cwd(workspace)
	.env(cargoEnvironment());

const targetDirectory = resolve(
	workspace,
	Bun.env.CARGO_TARGET_DIR ?? "target",
);
await mkdir(dirname(destination), { recursive: true });
await $`cp ${`${targetDirectory}/${target}/${profile.directory}/${LIBRARY}`} ${destination}`;

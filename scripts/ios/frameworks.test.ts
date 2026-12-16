import { readFileSync } from "node:fs";
import path from "node:path";

import { describe, expect, it } from "vitest";

const ROOT = path.join(import.meta.dirname, "../..");
const read = (file: string) => readFileSync(path.join(ROOT, file), "utf8");

// objc2 finds these crates' classes by name at run time, so a framework the app
// doesn't link fails only on a device where nothing else happened to load it
const LOOKED_UP_BY_NAME: Record<string, string> = {
	"objc2-avf-audio": "AVFAudio",
	"objc2-photos-ui": "PhotosUI",
	"objc2-ui-kit": "UIKit",
	"objc2-user-notifications": "UserNotifications",
};

// Foundation is always loaded, and the others are C functions the linker resolves
const SAFE = new Set([
	"objc2-audio-toolbox",
	"objc2-core-audio-types",
	"objc2-core-foundation",
	"objc2-foundation",
	"objc2-image-io",
]);

const IOS_SECTIONS = [
	`[target.'cfg(target_os = "ios")'.dependencies]`,
	`[target.'cfg(any(target_os = "ios", target_os = "macos"))'.dependencies]`,
];

function iosObjc2Crates(): string[] {
	const crates = new Set<string>();
	let inIosSection = false;
	for (const line of read("src-tauri/Cargo.toml").split("\n")) {
		if (line.startsWith("["))
			inIosSection = IOS_SECTIONS.includes(line.trim());
		const crate = /^(objc2-[a-z-]+)\s*=/.exec(line)?.[1];
		if (inIosSection && crate) crates.add(crate);
	}
	return [...crates].sort();
}

function appFrameworksPhase(): string {
	const project = read(
		"src-tauri/gen/apple/open-grind.xcodeproj/project.pbxproj",
	);
	const phase = project
		.split("isa = PBXFrameworksBuildPhase;")
		.slice(1)
		.find((block) => block.includes("libapp.a in Frameworks"));
	if (phase === undefined)
		throw new Error("no Frameworks phase links libapp.a");
	return phase.slice(0, phase.indexOf(");"));
}

describe("the iOS app", () => {
	const crates = iosObjc2Crates();

	it("finds the objc2 crates the iOS build uses", () => {
		expect(crates).toContain("objc2-photos-ui");
	});

	it.each(crates)("knows whether %s needs its framework linked", (crate) => {
		expect(
			crate in LOOKED_UP_BY_NAME || SAFE.has(crate),
			`${crate} is new: add it to LOOKED_UP_BY_NAME if it has Objective-C classes, else to SAFE`,
		).toBe(true);
	});

	it.each(crates.filter((crate) => crate in LOOKED_UP_BY_NAME))(
		"links the framework of %s",
		(crate) => {
			const framework = `${LOOKED_UP_BY_NAME[crate]}.framework`;
			expect(read("src-tauri/gen/apple/project.yml")).toContain(
				`- sdk: ${framework}`,
			);
			expect(appFrameworksPhase()).toContain(
				`${framework} in Frameworks`,
			);
		},
	);
});

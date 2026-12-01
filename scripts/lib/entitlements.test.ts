import { readFileSync } from "node:fs";
import path from "node:path";

import { describe, expect, it } from "vitest";

import { sameEntitlements } from "./entitlements";

const shipped = readFileSync(
	path.join(import.meta.dirname, "../../src-tauri/macos.entitlements.plist"),
	"utf-8",
);

const printedByCodesign = (entries: string) =>
	`<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "https://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict>${entries}</dict></plist>\n`;

const MICROPHONE = "<key>com.apple.security.device.audio-input</key><true/>";

describe("the macOS app's entitlements", () => {
	it("grant the microphone and nothing else", () => {
		expect(shipped).toBe(`<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>com.apple.security.device.audio-input</key>
	<true/>
</dict>
</plist>
`);
	});
});

describe("sameEntitlements", () => {
	it("accepts the entitlements as codesign prints them back", () => {
		expect(
			sameEntitlements({
				signed: printedByCodesign(MICROPHONE),
				allowed: shipped,
			}),
		).toBe(true);
	});

	it("accepts a binary without entitlements where none are allowed", () => {
		expect(sameEntitlements({ signed: "", allowed: "" })).toBe(true);
	});

	it("rejects a main executable without entitlements", () => {
		expect(sameEntitlements({ signed: "", allowed: shipped })).toBe(false);
	});

	it.each([
		["turns the microphone off", MICROPHONE.replace("true", "false")],
		[
			"has one more",
			`${MICROPHONE}<key>com.apple.security.get-task-allow</key><true/>`,
		],
		[
			"has another one instead",
			"<key>com.apple.security.device.camera</key><true/>",
		],
	])("rejects a main executable that %s", (_case, entries) => {
		expect(
			sameEntitlements({
				signed: printedByCodesign(entries),
				allowed: shipped,
			}),
		).toBe(false);
	});

	it.each([
		["the microphone", MICROPHONE],
		["an empty set", ""],
	])("rejects %s on a binary that may have none", (_case, entries) => {
		expect(
			sameEntitlements({
				signed: printedByCodesign(entries),
				allowed: "",
			}),
		).toBe(false);
	});
});

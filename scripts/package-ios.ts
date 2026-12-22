import { $ } from "bun";

import { verifyIpa } from "./ios/ipa";
import { uploadBlocker } from "./ios/release-checkout";
import { XCRUN } from "./lib/xcrun";

const root = Bun.fileURLToPath(new URL("..", import.meta.url)).replace(
	/\/$/,
	"",
);
const usage = "usage: bun run package:ios [-- --testflight [--upload]]";
const PROJECT = `${root}/src-tauri/gen/apple`;
const ARCHIVE = `${PROJECT}/build/open-grind_iOS.xcarchive`;
const APP = `${ARCHIVE}/Products/Applications/Open Grind.app`;
const EXPORTED = `${PROJECT}/build/arm64`;
const IPA = `${EXPORTED}/Open Grind.ipa`;
const EXPORT_OPTIONS = `${PROJECT}/ExportOptions.testflight.plist`;
const SIGNED_INSIDE_OUT = [
	{
		bundle: `${APP}/PlugIns/NotificationService.appex`,
		entitlements: `${PROJECT}/NotificationService/NotificationService.entitlements`,
	},
	{
		bundle: APP,
		entitlements: `${PROJECT}/open-grind_iOS/open-grind_iOS.entitlements`,
	},
];
const BUILD_ENVIRONMENT_LEAKS = [
	"DEVELOPER_DIR",
	"SDKROOT",
	"OPEN_GRIND_DEMO",
	"CARGO_ENCODED_RUSTFLAGS",
	"PUBLIC_TEST_INSETS",
];

const OFFICIAL_BUNDLE_IDENTIFIER = "org.opengrind.app";
const PUSH_SERVER_VALUES = [
	"OPEN_GRIND_PUSH_URL",
	"OPEN_GRIND_PUSH_RELAY_KEY",
	"OPEN_GRIND_PUSH_VAPID_KEY",
];

type AppStoreConnectKey = { id: string; issuer: string; path: string };

function fail(message: string): never {
	console.error(message);
	process.exit(1);
}

async function appStoreConnectKey(): Promise<AppStoreConnectKey> {
	const id = Bun.env.APP_STORE_CONNECT_KEY_ID;
	const issuer = Bun.env.APP_STORE_CONNECT_ISSUER;
	if (!id || !issuer) {
		fail(
			"set APP_STORE_CONNECT_KEY_ID and APP_STORE_CONNECT_ISSUER to an App Store Connect team API key with the Admin role, which Xcode needs to create the distribution certificate and profile",
		);
	}
	const path = `${Bun.env.HOME}/.appstoreconnect/private_keys/AuthKey_${id}.p8`;
	if (!(await Bun.file(path).exists())) fail(`${path} is missing`);
	return { id, issuer, path };
}

function buildEnvironment(): Record<string, string> {
	return Object.fromEntries(
		Object.entries(Bun.env).filter(
			(entry): entry is [string, string] =>
				entry[1] !== undefined &&
				!BUILD_ENVIRONMENT_LEAKS.includes(entry[0]),
		),
	);
}

async function officialUploadBlocker(): Promise<string | null> {
	const { version } = await Bun.file(
		`${root}/src-tauri/tauri.conf.json`,
	).json();
	const tag = `refs/tags/v${version}^{commit}`;
	const [head, tagged, changes] = await Promise.all([
		$`git -C ${root} rev-parse HEAD`.text(),
		$`git -C ${root} rev-parse --verify --quiet ${tag}`.nothrow().text(),
		$`git -C ${root} status --porcelain`.text(),
	]);
	return uploadBlocker({
		version,
		head: head.trim(),
		tagged: tagged.trim() || null,
		changes: changes.trimEnd(),
	});
}

async function archiveWithEntitlements(): Promise<void> {
	await $`rm -rf ${ARCHIVE}`;
	await $`bun tauri ios build --no-sign --archive-only --ci`
		.cwd(root)
		.env(buildEnvironment());
	for (const { bundle, entitlements } of SIGNED_INSIDE_OUT) {
		await $`codesign --force --sign - --generate-entitlement-der --entitlements ${entitlements} ${bundle}`;
	}
}

async function exportForAppStoreConnect(
	key: AppStoreConnectKey,
): Promise<void> {
	await $`rm -rf ${EXPORTED}`;
	await $`${XCRUN} xcodebuild -exportArchive -archivePath ${ARCHIVE} -exportPath ${EXPORTED} -exportOptionsPlist ${EXPORT_OPTIONS} -allowProvisioningUpdates -authenticationKeyPath ${key.path} -authenticationKeyID ${key.id} -authenticationKeyIssuerID ${key.issuer}`;
}

if (!Bun.argv.includes("--testflight")) {
	if (Bun.argv.length > 2) fail(usage);
	const sideload = Bun.spawn(["nix", "run", ".#build-ios"], {
		cwd: root,
		stdio: ["inherit", "inherit", "inherit"],
	});
	process.exit(await sideload.exited);
}

const { identifier, bundle } = await Bun.file(
	`${root}/src-tauri/tauri.ios.conf.json`,
).json();
const customPush = PUSH_SERVER_VALUES.filter((name) => Bun.env[name]);
if (identifier === OFFICIAL_BUNDLE_IDENTIFIER && customPush.length > 0) {
	fail(
		`${OFFICIAL_BUNDLE_IDENTIFIER} builds use push.opengrind.org; unset ${customPush.join(", ")}, or switch to your own team with scripts/ios-own-team.ts`,
	);
}
const uploads = Bun.argv.includes("--upload");
const blocker =
	identifier === OFFICIAL_BUNDLE_IDENTIFIER
		? await officialUploadBlocker()
		: null;
if (uploads && blocker !== null) {
	fail(
		`${OFFICIAL_BUNDLE_IDENTIFIER} uploads must be built from an unchanged checkout of the release tag, but ${blocker}`,
	);
}
const key = await appStoreConnectKey();
const bundleVersion: string = bundle.iOS.bundleVersion;

await archiveWithEntitlements();
await exportForAppStoreConnect(key);
await verifyIpa({ ipa: IPA, bundleVersion, distribution: "testflight" });
console.log(`built ${IPA} (CFBundleVersion ${bundleVersion})`);

const uploadCommand = [
	...XCRUN,
	"altool",
	"--upload-app",
	"--type",
	"ios",
	"--file",
	IPA,
	"--apiKey",
	key.id,
	"--apiIssuer",
	key.issuer,
];
if (uploads) {
	await $`${uploadCommand}`;
	console.log("uploaded; TestFlight lists the build once processing ends");
} else if (blocker !== null) {
	console.log(`not for upload: ${blocker}`);
} else {
	console.log(`upload with --upload, or run:\n${uploadCommand.join(" ")}`);
}

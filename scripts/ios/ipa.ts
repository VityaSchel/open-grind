import { existsSync } from "node:fs";

import { $ } from "bun";

import { XCRUN } from "../lib/xcrun";
import {
	importedSymbol,
	undeclaredCategories,
	usedCategories,
} from "./required-reason-apis";

export const IPA_APP = "Payload/Open Grind.app";
export const PLUGINS = "PlugIns";
const MANIFEST = "PrivacyInfo.xcprivacy";
const APP = { path: IPA_APP, executable: "Open Grind" };
const NOTIFICATION_SERVICE = {
	path: `${IPA_APP}/${PLUGINS}/NotificationService.appex`,
	executable: "NotificationService",
};
const FALSE_INFO_PLIST_KEYS = [
	"ITSAppUsesNonExemptEncryption",
	"MKSellsDigitalGoods",
];
const SHARED_VERSION_KEYS = ["CFBundleShortVersionString", "CFBundleVersion"];
const PUSH_ENVIRONMENT = "production";
const { identifier: BUNDLE_IDENTIFIER } = await Bun.file(
	new URL("../../src-tauri/tauri.ios.conf.json", import.meta.url),
).json();
const APP_GROUP = `group.${BUNDLE_IDENTIFIER}`;

export type IpaDistribution = "testflight" | "sideload";

type Bundle = { path: string; executable: string };

type Entitlements = {
	"aps-environment"?: string;
	"com.apple.security.application-groups"?: string[];
};

const lines = (output: string) => output.split("\n").filter(Boolean);

async function infoPlistValue({
	bundle,
	key,
}: {
	bundle: string;
	key: string;
}): Promise<string> {
	const read =
		await $`plutil -extract ${key} raw -o - ${`${bundle}/Info.plist`}`
			.nothrow()
			.quiet();
	return read.stdout.toString().trim();
}

async function requireDeclaredReasons({
	unpacked,
	bundle,
}: {
	unpacked: string;
	bundle: Bundle;
}): Promise<void> {
	const binary = `${unpacked}/${bundle.path}/${bundle.executable}`;
	const manifestPath = `${unpacked}/${bundle.path}/${MANIFEST}`;
	const symbols = new Set(
		lines(await $`${XCRUN} nm -u ${binary}`.text()).map(importedSymbol),
	);
	const strings = new Set(
		lines(await $`${XCRUN} strings -a ${binary}`.text()),
	);
	const manifest = existsSync(manifestPath)
		? JSON.parse(await $`plutil -convert json -o - ${manifestPath}`.text())
		: {};
	const missing = undeclaredCategories({
		used: usedCategories({ symbols, strings }),
		manifest,
	});
	if (missing.length > 0) {
		throw new Error(
			`${bundle.path} uses required-reason APIs that its ${MANIFEST} does not declare: ${missing.join(", ")}`,
		);
	}
}

async function requireSharedVersions(unpacked: string): Promise<void> {
	for (const key of SHARED_VERSION_KEYS) {
		const app = await infoPlistValue({
			bundle: `${unpacked}/${APP.path}`,
			key,
		});
		const extension = await infoPlistValue({
			bundle: `${unpacked}/${NOTIFICATION_SERVICE.path}`,
			key,
		});
		if (extension !== app) {
			throw new Error(
				`${NOTIFICATION_SERVICE.path} has ${key} ${extension}, the app has ${app}`,
			);
		}
	}
}

async function signedEntitlements({
	unpacked,
	bundle,
}: {
	unpacked: string;
	bundle: Bundle;
}): Promise<Entitlements> {
	const signed =
		await $`codesign -d --entitlements - --xml ${`${unpacked}/${bundle.path}`} | plutil -convert json -o - -`
			.nothrow()
			.quiet();
	if (signed.exitCode !== 0) {
		throw new Error(`${bundle.path} is not signed with entitlements`);
	}
	return JSON.parse(signed.stdout.toString());
}

async function requireProductionPush(unpacked: string): Promise<void> {
	const { "aps-environment": environment } = await signedEntitlements({
		unpacked,
		bundle: APP,
	});
	if (environment !== PUSH_ENVIRONMENT) {
		throw new Error(
			`${APP.path} is signed with aps-environment ${environment}, expected ${PUSH_ENVIRONMENT}`,
		);
	}
}

async function requireAppGroup({
	unpacked,
	bundle,
}: {
	unpacked: string;
	bundle: Bundle;
}): Promise<void> {
	const { "com.apple.security.application-groups": groups = [] } =
		await signedEntitlements({ unpacked, bundle });
	if (!groups.includes(APP_GROUP)) {
		throw new Error(`${bundle.path} is signed without ${APP_GROUP}`);
	}
}

async function requireNotificationService(unpacked: string): Promise<void> {
	if (!existsSync(`${unpacked}/${NOTIFICATION_SERVICE.path}`)) {
		throw new Error(`the IPA carries no ${NOTIFICATION_SERVICE.path}`);
	}
	await requireSharedVersions(unpacked);
	await requireDeclaredReasons({ unpacked, bundle: NOTIFICATION_SERVICE });
	await requireProductionPush(unpacked);
	await requireAppGroup({ unpacked, bundle: APP });
	await requireAppGroup({ unpacked, bundle: NOTIFICATION_SERVICE });
}

async function requireDistribution({
	unpacked,
	distribution,
}: {
	unpacked: string;
	distribution: IpaDistribution;
}): Promise<void> {
	switch (distribution) {
		case "testflight":
			await requireNotificationService(unpacked);
			return;
		case "sideload":
			if (existsSync(`${unpacked}/${IPA_APP}/${PLUGINS}`)) {
				throw new Error(`a sideload IPA must not carry ${PLUGINS}`);
			}
			return;
	}
}

export async function verifyIpa({
	ipa,
	bundleVersion,
	distribution,
}: {
	ipa: string;
	bundleVersion: string;
	distribution: IpaDistribution;
}): Promise<void> {
	const unpacked = (await $`mktemp -d`.text()).trim();
	try {
		await $`unzip -q ${ipa} -d ${unpacked}`;
		const app = `${unpacked}/${APP.path}`;
		if (!existsSync(`${app}/${MANIFEST}`)) {
			throw new Error(`${ipa} carries no ${MANIFEST}`);
		}
		for (const key of FALSE_INFO_PLIST_KEYS) {
			if ((await infoPlistValue({ bundle: app, key })) !== "false") {
				throw new Error(`${ipa} must set ${key} to false`);
			}
		}
		const built = await infoPlistValue({
			bundle: app,
			key: "CFBundleVersion",
		});
		if (built !== bundleVersion) {
			throw new Error(
				`${ipa} has CFBundleVersion ${built}, expected ${bundleVersion}`,
			);
		}
		await requireDeclaredReasons({ unpacked, bundle: APP });
		await requireDistribution({ unpacked, distribution });
	} finally {
		await $`rm -rf ${unpacked}`;
	}
}

import { basename, dirname, resolve } from "node:path";

import { $ } from "bun";

import { signAdHoc } from "./lib/ad-hoc-sign";
import { assetSuffix } from "./lib/asset-suffix";
import { archive, sourceDateStamp } from "./lib/deterministic-zip";
import { sameEntitlements } from "./lib/entitlements";
import { MACOS_TARGET, macosBundle } from "./lib/macos-bundle";
import { only } from "./lib/only";
import { XCRUN } from "./lib/xcrun";

const root = Bun.fileURLToPath(new URL("..", import.meta.url)).replace(
	/\/$/,
	"",
);
const profile = Bun.argv.includes("--debug") ? "debug" : "release";
const appStore = Bun.argv.includes("--app-store");
const variant = appStore
	? ["--config", `${root}/src-tauri/tauri.appstore.conf.json`]
	: [];
const features = appStore ? "keychain" : "keychain,private-api";
const bundles = macosBundle(root, profile);
const out = `${root}/src-tauri/target/${profile}/artifacts`;
const adHocOut = `${root}/src-tauri/target/${profile}/ad-hoc`;
const EXECUTABLE = "Contents/MacOS/open-grind";
const ENTITLEMENTS = `${root}/src-tauri/macos.entitlements.plist`;

const identity = Bun.env.MACOS_SIGN_IDENTITY ?? "-";
const adHoc = identity === "-";
const notary = await notaryCredentials();

const stamp = sourceDateStamp("build-macos");

const { version } = await Bun.file(`${root}/src-tauri/tauri.conf.json`).json();
const { identifier } = await Bun.file(
	`${root}/src-tauri/tauri.macos.conf.json`,
).json();
const APPLE_TEAM_LABEL = "Apple Developer team ID:";
const publishedKeys = (await Bun.file(`${root}/KEYS.md`).text())
	.split("\n")
	.map((line) => line.trim());
const teamLabel = publishedKeys.indexOf(APPLE_TEAM_LABEL);
const team = publishedKeys
	.slice(teamLabel + 1)
	.find((line) => /^[0-9A-Z]{10}$/.test(line));
if (teamLabel === -1 || !team) {
	throw new Error("KEYS.md publishes no Apple Developer team ID");
}
const DEVELOPER_ID_REQUIREMENT = `designated => identifier "${identifier}" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] /* exists */ and certificate leaf[field.1.2.840.113635.100.6.1.13] /* exists */ and certificate leaf[subject.OU] = ${team}`;
const zipName = appStore
	? `open-grind-v${version}-macos-appstore.zip`
	: `open-grind-v${version}${assetSuffix("zip")}`;

async function notaryCredentials(): Promise<string[] | undefined> {
	const keyId = Bun.env.MACOS_NOTARY_KEY_ID;
	const issuer = Bun.env.MACOS_NOTARY_ISSUER;
	if (!keyId && !issuer) return undefined;
	if (!keyId || !issuer) {
		throw new Error(
			"notarization needs both MACOS_NOTARY_KEY_ID and MACOS_NOTARY_ISSUER",
		);
	}
	if (adHoc) {
		throw new Error(
			"notarization needs MACOS_SIGN_IDENTITY set to a Developer ID",
		);
	}
	const key = `${Bun.env.HOME}/.appstoreconnect/private_keys/AuthKey_${keyId}.p8`;
	if (!(await Bun.file(key).exists())) {
		throw new Error(`${key} is missing`);
	}
	return ["--key", key, "--key-id", keyId, "--issuer", issuer];
}

const SYSTEM_DYLIBS = ["libiconv.2.dylib"];

async function useSystemDylibs(binary: string): Promise<void> {
	const linked = await $`otool -L ${binary}`.text();
	const fromStore = [
		...new Set(linked.match(/\/nix\/store\/\S+\.dylib/g) ?? []),
	];
	for (const ref of fromStore) {
		const name = ref.split("/").pop()!;
		if (!SYSTEM_DYLIBS.includes(name)) {
			throw new Error(
				`${name} is linked from the Nix store and has no system counterpart, so the app would not launch off this machine`,
			);
		}
		await $`install_name_tool -change ${ref} /usr/lib/${name} ${binary}`.quiet();
	}
}

async function unpack(zip: string): Promise<string> {
	const into = (await $`mktemp -d`.text()).trim();
	await $`ditto -x -k ${zip} ${into}`;
	return only("*.app", into);
}

async function notarize(zip: string, credentials: string[]): Promise<void> {
	const submitted =
		await $`${XCRUN} notarytool submit ${zip} ${credentials} --wait --output-format json`
			.nothrow()
			.quiet();
	let outcome: { id: string; status: string };
	try {
		outcome = JSON.parse(submitted.stdout.toString());
	} catch {
		throw new Error(`notarytool submit failed:\n${submitted.stderr}`);
	}
	const { id, status } = outcome;
	if (status === "Accepted") return;
	const log = await $`${XCRUN} notarytool log ${id} ${credentials}`
		.nothrow()
		.text();
	throw new Error(`notarization ended ${status}:\n${log}`);
}

async function resignAdHoc(zip: string, into: string): Promise<void> {
	const app = await unpack(zip);
	const repacked = `${dirname(app)}/repacked.zip`;
	await archive({ root: app, zip: repacked, stamp });
	const { exitCode } = await $`cmp -s ${repacked} ${zip}`.nothrow();
	if (exitCode !== 0) {
		throw new Error(
			`${zip} differs from a zip of only ${basename(app)} packed at this commit`,
		);
	}
	await $`rm -f ${app}/Contents/CodeResources`;
	await signAdHoc({
		bundle: app,
		executable: EXECUTABLE,
		hardenedRuntime: true,
		entitlements: ENTITLEMENTS,
	});
	await archive({ root: app, zip: into, stamp });
	await $`rm -rf ${dirname(app)}`;
}

const MACH_O_MAGIC = ["cffaedfe", "cafebabe"];
const APP_ICON = "AppIcon";

async function machOs(app: string): Promise<string[]> {
	const paths: string[] = [];
	for await (const path of new Bun.Glob("**").scan({ cwd: app })) {
		const head = await Bun.file(`${app}/${path}`).slice(0, 4).bytes();
		if (MACH_O_MAGIC.includes(Buffer.from(head).toString("hex"))) {
			paths.push(path);
		}
	}
	return paths;
}

type Signature = "ad-hoc" | "Developer ID" | "notarized";

async function verifyShipped(zip: string, signature: Signature): Promise<void> {
	const shipped = await unpack(zip);
	await $`codesign --verify --strict --deep ${shipped}`;
	const iconName =
		await $`/usr/bin/plutil -extract CFBundleIconName raw -o - ${shipped}/Contents/Info.plist`
			.nothrow()
			.quiet();
	if (iconName.stdout.toString().trim() !== APP_ICON) {
		throw new Error(`${shipped} ships without its Liquid Glass icon`);
	}
	const allowed = await Bun.file(ENTITLEMENTS).text();
	const binaries = await machOs(shipped);
	if (!binaries.includes(EXECUTABLE)) {
		throw new Error(`${shipped} ships without ${EXECUTABLE}`);
	}
	for (const path of binaries) {
		const file = `${shipped}/${path}`;
		const archs = (await $`lipo -archs ${file}`.text()).trim().split(" ");
		for (const arch of archs) {
			const { stderr } = await $`codesign -dv -a ${arch} ${file}`.quiet();
			if (!/flags=0x[0-9a-f]+\([^)]*runtime/.test(stderr.toString())) {
				throw new Error(
					`${path} (${arch}) is signed without the hardened runtime`,
				);
			}
			const entitlements =
				await $`codesign -d -a ${arch} --entitlements - --xml ${file}`.quiet();
			const signed = entitlements.stdout.toString();
			if (
				!sameEntitlements({
					signed,
					allowed: path === EXECUTABLE ? allowed : "",
				})
			) {
				throw new Error(
					`${path} (${arch}) is signed with unexpected entitlements:\n${signed || "none"}`,
				);
			}
		}
	}
	if (signature !== "ad-hoc") {
		const { stdout } = await $`codesign -d -r- ${shipped}`.quiet();
		if (stdout.toString().trim() !== DEVELOPER_ID_REQUIREMENT) {
			throw new Error(
				`${shipped} has an unexpected requirement:\n${stdout}`,
			);
		}
	}
	if (signature === "notarized") {
		const stapled = await $`${XCRUN} stapler validate ${shipped}`
			.nothrow()
			.quiet();
		if (stapled.exitCode !== 0) {
			throw new Error(`${shipped} has no valid notarization ticket`);
		}
		const { stderr } =
			await $`/usr/sbin/spctl --assess --type execute -vv ${shipped}`
				.nothrow()
				.quiet();
		if (!stderr.toString().includes("source=Notarized Developer ID")) {
			throw new Error(`Gatekeeper rejects the shipped app:\n${stderr}`);
		}
	}
	await $`rm -rf ${dirname(shipped)}`;
}

async function sha256(file: string): Promise<string> {
	return new Bun.CryptoHasher("sha256")
		.update(await Bun.file(file).bytes())
		.digest("hex");
}

async function assertReproduces(zip: string, reference: string): Promise<void> {
	const resigned = `${adHocOut}/resigned-${basename(zip)}`;
	await resignAdHoc(zip, resigned);
	const { exitCode } = await $`cmp -s ${resigned} ${reference}`.nothrow();
	if (exitCode !== 0) {
		throw new Error(
			`${resigned}, the shipped app re-signed ad-hoc, differs from the ad-hoc build ${reference}`,
		);
	}
	await $`rm -f ${resigned}`;
}

async function reproduce(published: string): Promise<void> {
	await $`mkdir -p ${adHocOut}`;
	const resigned = `${adHocOut}/${basename(published)}`;
	await verifyShipped(resolve(published), "notarized");
	await resignAdHoc(resolve(published), resigned);
	console.log(`
${resigned}
  sha256 ${await sha256(resigned)}`);
}

async function build(): Promise<void> {
	await $`bun run tauri build ${profile === "debug" ? ["--debug"] : []} ${variant} --no-sign --features ${features} --target ${MACOS_TARGET} --bundles app`.cwd(
		root,
	);

	await $`rm -rf ${out} ${adHocOut}`;
	await $`mkdir -p ${out}`;

	const app = await only("*.app", bundles);
	await useSystemDylibs(`${app}/${EXECUTABLE}`);
	const zip = `${out}/${zipName}`;

	if (adHoc) {
		await signAdHoc({
			bundle: app,
			executable: EXECUTABLE,
			hardenedRuntime: true,
			entitlements: ENTITLEMENTS,
		});
		await archive({ root: app, zip, stamp });
		await verifyShipped(zip, "ad-hoc");
		console.log(`
${zip}
  sha256 ${await sha256(zip)}
  signed ad-hoc (not distributable)`);
		return;
	}

	const reference = `${adHocOut}/${zipName}`;
	const unsigned = `${adHocOut}/${basename(app)}`;
	await $`mkdir -p ${adHocOut}`;
	await $`ditto ${app} ${unsigned}`;
	await signAdHoc({
		bundle: unsigned,
		executable: EXECUTABLE,
		hardenedRuntime: true,
		entitlements: ENTITLEMENTS,
	});
	await archive({ root: unsigned, zip: reference, stamp });
	await $`rm -rf ${unsigned}`;

	await $`codesign --force --sign ${identity} --options runtime --entitlements ${ENTITLEMENTS} --timestamp ${app}`;
	if (notary) {
		await archive({ root: app, zip, stamp });
		await notarize(zip, notary);
		await $`${XCRUN} stapler staple ${app}`.quiet();
	}
	await archive({ root: app, zip, stamp });
	await verifyShipped(zip, notary ? "notarized" : "Developer ID");
	await assertReproduces(zip, reference);

	console.log(`
${zip}
  sha256 ${await sha256(zip)}
  signed ${identity}
  notarized ${notary ? "yes, ticket stapled" : "no"}
  re-signed ad-hoc it matches ${reference}
  sha256 ${await sha256(reference)}`);
}

const resignIndex = Bun.argv.indexOf("--resign-ad-hoc");
if (resignIndex === -1) {
	await build();
} else {
	const published = Bun.argv[resignIndex + 1];
	if (!published) throw new Error("--resign-ad-hoc needs a zip path");
	await reproduce(published);
}

const usage = "usage: bun scripts/ios-own-team.ts <bundle-id> <team-id>";
const root = Bun.fileURLToPath(new URL("..", import.meta.url)).replace(
	/\/$/,
	"",
);
const TAURI_IOS_CONF = `${root}/src-tauri/tauri.ios.conf.json`;
const APPLE = `${root}/src-tauri/gen/apple`;
const NOTIFICATION_SERVICE = "NotificationService";

type Identity = { bundleId: string; team: string };
type Rewrite = { file: string; pattern: RegExp; to: string };

function fail(message: string): never {
	console.error(message);
	process.exit(1);
}

const escaped = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

function parseArguments(): Identity {
	const [bundleId, team] = Bun.argv.slice(2);
	if (!bundleId || !team || Bun.argv.length !== 4) fail(usage);
	if (!/^[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+$/.test(bundleId)) {
		fail(`${bundleId} is not a bundle ID like org.example.grind`);
	}
	if (!/^[A-Z0-9]{10}$/.test(team)) {
		fail(`${team} is not a team ID: 10 capital letters and digits`);
	}
	return { bundleId, team };
}

function rewrites(from: Identity, to: Identity): Rewrite[] {
	const extension = (identity: Identity) =>
		`${identity.bundleId}.${NOTIFICATION_SERVICE}`;
	const group = (identity: Identity) => `group.${identity.bundleId}`;
	const project = `${APPLE}/project.yml`;
	const pbxproj = `${APPLE}/open-grind.xcodeproj/project.pbxproj`;
	return [
		{
			file: project,
			pattern: new RegExp(
				`(bundleIdPrefix: )${escaped(from.bundleId)}$`,
				"gm",
			),
			to: `$1${to.bundleId}`,
		},
		{
			file: project,
			pattern: new RegExp(
				`(PRODUCT_BUNDLE_IDENTIFIER: )${escaped(from.bundleId)}$`,
				"gm",
			),
			to: `$1${to.bundleId}`,
		},
		{
			file: project,
			pattern: new RegExp(
				`(PRODUCT_BUNDLE_IDENTIFIER: )${escaped(extension(from))}$`,
				"gm",
			),
			to: `$1${extension(to)}`,
		},
		{
			file: project,
			pattern: new RegExp(`(DEVELOPMENT_TEAM: )${from.team}$`, "gm"),
			to: `$1${to.team}`,
		},
		{
			file: pbxproj,
			pattern: new RegExp(
				`(PRODUCT_BUNDLE_IDENTIFIER = )${escaped(from.bundleId)};`,
				"g",
			),
			to: `$1${to.bundleId};`,
		},
		{
			file: pbxproj,
			pattern: new RegExp(
				`(PRODUCT_BUNDLE_IDENTIFIER = )${escaped(extension(from))};`,
				"g",
			),
			to: `$1${extension(to)};`,
		},
		{
			file: pbxproj,
			pattern: new RegExp(`(DEVELOPMENT_TEAM = )"${from.team}";`, "g"),
			to: `$1"${to.team}";`,
		},
		...[
			`${APPLE}/open-grind_iOS/open-grind_iOS.entitlements`,
			`${APPLE}/${NOTIFICATION_SERVICE}/${NOTIFICATION_SERVICE}.entitlements`,
		].map((file) => ({
			file,
			pattern: new RegExp(
				`(<string>)${escaped(group(from))}(</string>)`,
				"g",
			),
			to: `$1${group(to)}$2`,
		})),
		{
			file: `${APPLE}/ExportOptions.testflight.plist`,
			pattern: new RegExp(
				`(<key>teamID</key>\\s*<string>)${from.team}(</string>)`,
				"g",
			),
			to: `$1${to.team}$2`,
		},
	];
}

const conf = await Bun.file(TAURI_IOS_CONF).json();
const current: Identity = {
	bundleId: conf.identifier,
	team: conf.bundle.iOS.developmentTeam,
};
const wanted = parseArguments();

const edited = new Map<string, string>();
for (const { file, pattern, to } of rewrites(current, wanted)) {
	const text = edited.get(file) ?? (await Bun.file(file).text());
	if (!pattern.test(text)) {
		fail(
			`${file.slice(root.length + 1)} has no ${pattern.source}; rewrite it by hand or start from a clean checkout`,
		);
	}
	edited.set(file, text.replace(pattern, to));
}

conf.identifier = wanted.bundleId;
conf.bundle.iOS.developmentTeam = wanted.team;
await Bun.write(TAURI_IOS_CONF, `${JSON.stringify(conf, null, "\t")}\n`);
for (const [file, text] of edited) await Bun.write(file, text);

console.log(
	`The iPhone app is now ${wanted.bundleId} (team ${wanted.team}), its notification service extension ${wanted.bundleId}.${NOTIFICATION_SERVICE}, its app group group.${wanted.bundleId}.`,
);

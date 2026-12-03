import { hashText } from "./hash";
import type { CreditEntry, CreditsChunk } from "./types";

const textsDir = new URL("texts/", import.meta.url);

const textFiles = [
	"apache-2.0.txt",
	"bigint-license.txt",
	"boxicons-license.txt",
	"cc-by-3.0.txt",
	"cc-by-4.0.txt",
	"coolicons-license.txt",
	"fastdoubleparser-notice.txt",
	"jackson-core-notice.txt",
	"jackson-notice.txt",
	"noto-emoji-notice.txt",
	"phosphor-icons-license.txt",
	"pictogrammers-free-license.txt",
	"protobuf-license.txt",
	"shadcn-svelte-license.txt",
	"tabler-icons-license.txt",
	"zvidlib-license.txt",
] as const;

type TextId = (typeof textFiles)[number];

const loadTexts = async () =>
	new Map(
		await Array.fromAsync(
			textFiles,
			async (file) =>
				[file, await Bun.file(new URL(file, textsDir)).text()] as const,
		),
	);

// sdk-dependencies/universalRelease/sdkDependencies.txt minus BOMs and KMP -jvm/-android halves
export const universalReleaseApk: Record<string, string> = {
	"androidx.activity:activity": "1.10.1",
	"androidx.activity:activity-ktx": "1.10.1",
	"androidx.annotation:annotation": "1.9.1",
	"androidx.annotation:annotation-experimental": "1.4.1",
	"androidx.appcompat:appcompat": "1.7.1",
	"androidx.appcompat:appcompat-resources": "1.7.1",
	"androidx.arch.core:core-common": "2.2.0",
	"androidx.arch.core:core-runtime": "2.2.0",
	"androidx.browser:browser": "1.8.0",
	"androidx.cardview:cardview": "1.0.0",
	"androidx.collection:collection": "1.1.0",
	"androidx.concurrent:concurrent-futures": "1.1.0",
	"androidx.constraintlayout:constraintlayout": "2.0.1",
	"androidx.constraintlayout:constraintlayout-solver": "2.0.1",
	"androidx.coordinatorlayout:coordinatorlayout": "1.1.0",
	"androidx.core:core": "1.13.1",
	"androidx.core:core-ktx": "1.13.1",
	"androidx.core:core-viewtree": "1.0.0",
	"androidx.cursoradapter:cursoradapter": "1.0.0",
	"androidx.customview:customview": "1.1.0",
	"androidx.documentfile:documentfile": "1.0.0",
	"androidx.drawerlayout:drawerlayout": "1.1.1",
	"androidx.dynamicanimation:dynamicanimation": "1.0.0",
	"androidx.emoji2:emoji2": "1.3.0",
	"androidx.emoji2:emoji2-views-helper": "1.3.0",
	"androidx.fragment:fragment": "1.5.4",
	"androidx.interpolator:interpolator": "1.0.0",
	"androidx.legacy:legacy-support-core-utils": "1.0.0",
	"androidx.lifecycle:lifecycle-common": "2.10.0",
	"androidx.lifecycle:lifecycle-livedata": "2.10.0",
	"androidx.lifecycle:lifecycle-livedata-core": "2.10.0",
	"androidx.lifecycle:lifecycle-livedata-core-ktx": "2.10.0",
	"androidx.lifecycle:lifecycle-process": "2.10.0",
	"androidx.lifecycle:lifecycle-runtime": "2.10.0",
	"androidx.lifecycle:lifecycle-runtime-ktx": "2.10.0",
	"androidx.lifecycle:lifecycle-viewmodel": "2.10.0",
	"androidx.lifecycle:lifecycle-viewmodel-ktx": "2.10.0",
	"androidx.lifecycle:lifecycle-viewmodel-savedstate": "2.10.0",
	"androidx.loader:loader": "1.0.0",
	"androidx.localbroadcastmanager:localbroadcastmanager": "1.0.0",
	"androidx.print:print": "1.0.0",
	"androidx.profileinstaller:profileinstaller": "1.4.0",
	"androidx.recyclerview:recyclerview": "1.1.0",
	"androidx.resourceinspection:resourceinspection-annotation": "1.0.1",
	"androidx.savedstate:savedstate": "1.4.0",
	"androidx.savedstate:savedstate-ktx": "1.4.0",
	"androidx.startup:startup-runtime": "1.1.1",
	"androidx.tracing:tracing": "1.0.0",
	"androidx.transition:transition": "1.5.0",
	"androidx.vectordrawable:vectordrawable": "1.1.0",
	"androidx.vectordrawable:vectordrawable-animated": "1.1.0",
	"androidx.versionedparcelable:versionedparcelable": "1.1.1",
	"androidx.viewpager2:viewpager2": "1.0.0",
	"androidx.viewpager:viewpager": "1.0.0",
	"androidx.webkit:webkit": "1.14.0",
	"com.fasterxml.jackson.core:jackson-annotations": "2.15.3",
	"com.fasterxml.jackson.core:jackson-core": "2.15.3",
	"com.fasterxml.jackson.core:jackson-databind": "2.15.3",
	"com.google.android.material:material": "1.12.0",
	"com.google.code.findbugs:jsr305": "3.0.2",
	"com.google.code.gson:gson": "2.13.2",
	"com.google.crypto.tink:tink": "1.23.0",
	"com.google.errorprone:error_prone_annotations": "2.41.0",
	"com.google.guava:listenablefuture": "1.0",
	"com.google.protobuf:protobuf-java": "4.33.6",
	"org.jetbrains.kotlin:kotlin-stdlib": "2.2.10",
	"org.jetbrains.kotlinx:kotlinx-coroutines-android": "1.9.0",
	"org.jetbrains.kotlinx:kotlinx-coroutines-core": "1.9.0",
	"org.jetbrains.kotlinx:kotlinx-serialization-core": "1.7.3",
	"org.jetbrains:annotations": "23.0.0",
	"org.jspecify:jspecify": "1.0.0",
	"org.unifiedpush.android:connector": "3.3.5",
};

const jetpack = "https://developer.android.com/jetpack/androidx";

const androidHomepages: Record<string, string> = {
	"com.fasterxml.jackson.core:jackson-annotations":
		"https://github.com/FasterXML/jackson-annotations",
	"com.fasterxml.jackson.core:jackson-core":
		"https://github.com/FasterXML/jackson-core",
	"com.fasterxml.jackson.core:jackson-databind":
		"https://github.com/FasterXML/jackson-databind",
	"com.google.android.material:material":
		"https://github.com/material-components/material-components-android",
	"com.google.code.findbugs:jsr305":
		"https://github.com/findbugsproject/findbugs",
	"com.google.code.gson:gson": "https://github.com/google/gson",
	"com.google.crypto.tink:tink": "https://github.com/tink-crypto/tink-java",
	"com.google.errorprone:error_prone_annotations":
		"https://github.com/google/error-prone",
	"com.google.guava:listenablefuture": "https://github.com/google/guava",
	"com.google.protobuf:protobuf-java":
		"https://github.com/protocolbuffers/protobuf",
	"org.jetbrains.kotlin:kotlin-stdlib": "https://github.com/JetBrains/kotlin",
	"org.jetbrains.kotlinx:kotlinx-coroutines-android":
		"https://github.com/Kotlin/kotlinx.coroutines",
	"org.jetbrains.kotlinx:kotlinx-coroutines-core":
		"https://github.com/Kotlin/kotlinx.coroutines",
	"org.jetbrains.kotlinx:kotlinx-serialization-core":
		"https://github.com/Kotlin/kotlinx.serialization",
	"org.jetbrains:annotations":
		"https://github.com/JetBrains/java-annotations",
	"org.jspecify:jspecify": "https://jspecify.dev",
	"org.unifiedpush.android:connector":
		"https://codeberg.org/UnifiedPush/android-connector",
};

const homepageOf = (coordinate: string) => {
	const url = coordinate.startsWith("androidx.")
		? jetpack
		: androidHomepages[coordinate];
	if (!url) throw new Error(`no homepage for ${coordinate}`);
	return url;
};

type ManualEntry = Omit<CreditEntry, "textHashes"> & { texts: TextId[] };

const androidNotices: Record<string, TextId> = {
	"com.fasterxml.jackson.core:jackson-annotations": "jackson-notice.txt",
	"com.fasterxml.jackson.core:jackson-core": "jackson-core-notice.txt",
	"com.fasterxml.jackson.core:jackson-databind": "jackson-notice.txt",
};

type AndroidLicense = Pick<ManualEntry, "spdx" | "texts">;

const androidLicenseOverrides: Record<string, AndroidLicense> = {
	"com.google.protobuf:protobuf-java": {
		spdx: "BSD-3-Clause",
		texts: ["protobuf-license.txt"],
	},
};

const androidLicenseOf = (coordinate: string): AndroidLicense =>
	androidLicenseOverrides[coordinate] ?? {
		spdx: "Apache-2.0",
		texts: ["apache-2.0.txt" as const, androidNotices[coordinate]].filter(
			(id) => id !== undefined,
		),
	};

const bundledOutsideNodeModules: ManualEntry[] = [
	{
		id: "fastdoubleparser",
		name: "FastDoubleParser (shaded into jackson-core)",
		ecosystem: "android",
		platform: "android",
		spdx: "MIT",
		url: "https://github.com/wrandelshofer/FastDoubleParser",
		texts: ["fastdoubleparser-notice.txt"],
	},
	{
		id: "tbuktu-bigint",
		name: "bigint (shaded into FastDoubleParser)",
		ecosystem: "android",
		platform: "android",
		spdx: "BSD-2-Clause",
		url: "https://github.com/tbuktu/bigint",
		texts: ["bigint-license.txt"],
	},
	{
		id: "noto-emoji",
		name: "Noto Emoji",
		ecosystem: "asset",
		spdx: "Apache-2.0",
		url: "https://github.com/googlefonts/noto-emoji",
		texts: ["apache-2.0.txt", "noto-emoji-notice.txt"],
	},
	{
		id: "boxicons",
		name: "Boxicons (door and pizza disguise icons, door modified)",
		version: "1.0.5",
		ecosystem: "asset",
		spdx: "MIT",
		url: "https://github.com/box-icons/boxicons-core",
		texts: ["boxicons-license.txt"],
	},
	{
		id: "coolicons",
		name: "coolicons (signal disguise icon, modified)",
		version: "5.2.0",
		ecosystem: "asset",
		spdx: "MIT",
		url: "https://github.com/krystonschwarze/coolicons",
		texts: ["coolicons-license.txt"],
	},
	{
		id: "phosphor-icons",
		name: "Phosphor Icons (disguise icons)",
		version: "2.1.1",
		ecosystem: "asset",
		spdx: "MIT",
		url: "https://github.com/phosphor-icons/core",
		texts: ["phosphor-icons-license.txt"],
	},
	{
		id: "tabler-icons",
		name: "Tabler Icons (chat disguise icon)",
		version: "3.50.0",
		ecosystem: "asset",
		spdx: "MIT",
		url: "https://github.com/tabler/tabler-icons",
		texts: ["tabler-icons-license.txt"],
	},
	{
		id: "material-design-icons",
		name: "Material Design Icons by Pictogrammers (hook disguise icon)",
		version: "7.4.47",
		ecosystem: "asset",
		spdx: "Apache-2.0",
		url: "https://github.com/Templarian/MaterialDesign",
		texts: ["pictogrammers-free-license.txt", "apache-2.0.txt"],
	},
	{
		id: "google-material-icons",
		name: "Material Icons and Material Symbols by Google (disguise icons)",
		ecosystem: "asset",
		spdx: "Apache-2.0",
		url: "https://github.com/google/material-design-icons",
		texts: ["apache-2.0.txt"],
	},
	{
		id: "remixicon",
		name: "Remix Icon (SIM card disguise icon)",
		version: "4.8.0",
		ecosystem: "asset",
		spdx: "Apache-2.0",
		url: "https://github.com/Remix-Design/RemixIcon",
		texts: ["apache-2.0.txt"],
	},
	{
		id: "solar-icons",
		name: "Solar icons by 480 Design (dumbbell, wind and cat disguise icons, modified)",
		ecosystem: "asset",
		spdx: "CC-BY-4.0",
		url: "https://www.figma.com/community/file/1166831539721848736",
		texts: ["cc-by-4.0.txt"],
	},
	{
		id: "streamline-core",
		name: "Streamline Core by Streamline (bus disguise icon)",
		ecosystem: "asset",
		spdx: "CC-BY-4.0",
		url: "https://streamlinehq.com",
		texts: ["cc-by-4.0.txt"],
	},
	{
		id: "twemoji",
		name: "Twemoji by Twitter, Inc. and other contributors (eggplant disguise icon)",
		version: "17.0.3",
		ecosystem: "asset",
		spdx: "CC-BY-4.0",
		url: "https://github.com/jdecked/twemoji",
		texts: ["cc-by-4.0.txt"],
	},
	{
		id: "game-icons-fishing-pole",
		name: "Fishing pole by Delapouite from game-icons.net (disguise icon, modified)",
		ecosystem: "asset",
		spdx: "CC-BY-3.0",
		url: "https://game-icons.net",
		texts: ["cc-by-3.0.txt"],
	},
	{
		id: "shadcn-svelte",
		name: "shadcn-svelte",
		version: "1.7.0",
		ecosystem: "npm",
		spdx: "MIT",
		url: "https://shadcn-svelte.com",
		texts: ["shadcn-svelte-license.txt"],
	},
	{
		id: "zvidlib-aac-encoder",
		name: "zvidlib-aac-encoder 0.5.61 (voice message encoder, modified)",
		ecosystem: "rust",
		spdx: "MIT",
		url: "https://github.com/lsegal/zvidlib",
		texts: ["zvidlib-license.txt"],
	},
];

export const collectManualCredits = async (): Promise<CreditsChunk> => {
	const texts = await loadTexts();
	const hashOf = (id: TextId) => hashText(texts.get(id)!);

	const android = Object.entries(universalReleaseApk).map(
		([coordinate, version]): ManualEntry => ({
			id: coordinate,
			name: coordinate,
			version,
			ecosystem: "android",
			platform: "android",
			url: homepageOf(coordinate),
			...androidLicenseOf(coordinate),
		}),
	);

	return {
		entries: [...android, ...bundledOutsideNodeModules].map(
			({ texts: ids, ...entry }) => ({
				...entry,
				textHashes: ids.map(hashOf),
			}),
		),
		texts: Object.fromEntries(
			[...texts.values()].map((text) => [hashText(text), text]),
		),
	};
};

import sharp from "sharp";
import { writeEncodings } from "./encoding";

const SCREENSHOTS_DIR = Bun.fileURLToPath(
	new URL(
		"../../fastlane/metadata/android/en-US/images/phoneScreenshots/",
		import.meta.url,
	),
);
const CONTRIB_DIR = Bun.fileURLToPath(
	new URL("../../contrib/", import.meta.url),
);
const HERO_NAME = "hero";

const SCREENSHOT = { width: 1080, height: 1920 };
const PHONE = { width: 374, height: 665 };
const GAP = 32;
const CORNER_RADIUS = 26;
const RIM_WIDTH = 2;
const RIM_COLOR = "#232323";
const TRANSPARENT = { r: 0, g: 0, b: 0, alpha: 0 };

const BROWSE = 1;
const CHAT = 2;
const FILTERS = 4;
const LAYOUTS = { "1x3": [BROWSE, FILTERS, CHAT], "1x2": [BROWSE, CHAT] };

const CORNER_MASK = Buffer.from(
	`<svg xmlns="http://www.w3.org/2000/svg" width="${PHONE.width}" height="${PHONE.height}">` +
		`<rect width="${PHONE.width}" height="${PHONE.height}" rx="${CORNER_RADIUS}" fill="#fff"/>` +
		`</svg>`,
);
const RIM = Buffer.from(
	`<svg xmlns="http://www.w3.org/2000/svg" width="${PHONE.width}" height="${PHONE.height}">` +
		`<rect x="${RIM_WIDTH / 2}" y="${RIM_WIDTH / 2}" width="${PHONE.width - RIM_WIDTH}" height="${PHONE.height - RIM_WIDTH}" ` +
		`rx="${CORNER_RADIUS - RIM_WIDTH / 2}" fill="none" stroke="${RIM_COLOR}" stroke-width="${RIM_WIDTH}"/>` +
		`</svg>`,
);

async function phone(scene: number): Promise<Buffer> {
	const path = `${SCREENSHOTS_DIR}${scene}.jpeg`;
	const screenshot = sharp(path);
	const { width, height } = await screenshot.metadata();
	if (width !== SCREENSHOT.width || height !== SCREENSHOT.height) {
		throw new Error(
			`${path} is ${width}x${height}, not the ${SCREENSHOT.width}x${SCREENSHOT.height} every phone screenshot must be`,
		);
	}
	const rounded = await screenshot
		.resize(PHONE.width, PHONE.height, { kernel: "lanczos3" })
		.composite([{ input: CORNER_MASK, blend: "dest-in" }])
		.png()
		.toBuffer();
	return sharp(rounded)
		.composite([{ input: RIM }])
		.png()
		.toBuffer();
}

async function compose(scenes: number[]): Promise<Buffer> {
	const phones = await Promise.all(
		scenes.map(async (scene, position) => ({
			input: await phone(scene),
			left: position * (PHONE.width + GAP),
			top: 0,
		})),
	);
	return sharp({
		create: {
			width: scenes.length * PHONE.width + (scenes.length - 1) * GAP,
			height: PHONE.height,
			channels: 4,
			background: TRANSPARENT,
		},
	})
		.composite(phones)
		.png()
		.toBuffer();
}

for (const [name, scenes] of Object.entries(LAYOUTS)) {
	await writeEncodings({
		image: await compose(scenes),
		basePath: `${CONTRIB_DIR}${HERO_NAME}-${name}`,
	});
}

import { chromium } from "@playwright/test";
import sharp from "sharp";

import { AVIF } from "./encoding";
import { STORE_LOCALES } from "./messages";

const WIDTH = 1024;
const HEIGHT = 500;
const SCALE = 2;

const TEXTS: Record<string, { subtitle: string; tagline: string }> = {
	"en-US": {
		subtitle: "Unofficial Grindr client",
		tagline:
			"Free, open source client with no ads, no trackers and no paywalls, driven by the community",
	},
	"fr-FR": {
		subtitle: "Client Grindr non officiel",
		tagline:
			"Client gratuit et open source, sans publicités, sans traqueurs ni paywalls, porté par la communauté",
	},
	"ru-RU": {
		subtitle: "Неофициальный клиент Grindr",
		tagline:
			"Бесплатный клиент с открытым кодом без рекламы, трекеров и платных функций, развиваемый сообществом",
	},
};

const PHONES = [
	{ file: "1.jpeg", left: 20, top: 120 },
	{ file: "3.jpeg", left: 185, top: 45 },
	{ file: "2.jpeg", left: 277, top: 84 },
];

const BANNER = Bun.fileURLToPath(
	new URL("../../contrib/banner.avif", import.meta.url),
);
const BANNER_STORE = "en-US";
const METADATA_DIR = Bun.fileURLToPath(
	new URL("../../fastlane/metadata/android/", import.meta.url),
);
const FONTS_DIR = Bun.fileURLToPath(
	new URL(
		"../../node_modules/@fontsource-variable/ibm-plex-sans/files/",
		import.meta.url,
	),
);
const FONT_FILES = [
	"ibm-plex-sans-latin-wght-normal.woff2",
	"ibm-plex-sans-latin-ext-wght-normal.woff2",
	"ibm-plex-sans-cyrillic-wght-normal.woff2",
];

async function dataUrl(path: string, type: string): Promise<string> {
	const bytes = await Bun.file(path).bytes();
	return `data:${type};base64,${Buffer.from(bytes).toString("base64")}`;
}

function escapeHtml(text: string): string {
	return text
		.replaceAll("&", "&amp;")
		.replaceAll("<", "&lt;")
		.replaceAll(">", "&gt;");
}

async function html(store: string): Promise<string> {
	const texts = TEXTS[store];
	if (!texts) throw new Error(`No feature graphic text for ${store}`);
	const fonts = await Promise.all(
		FONT_FILES.map(
			async (file) =>
				`@font-face { font-family: "Plex"; font-weight: 100 700; src: url(${await dataUrl(`${FONTS_DIR}${file}`, "font/woff2")}) format("woff2"); }`,
		),
	);
	const phones = await Promise.all(
		PHONES.map(
			async ({ file, left, top }, index) =>
				`<img class="phone" style="left:${left}px;top:${top}px;z-index:${index}" src="${await dataUrl(`${METADATA_DIR}${store}/images/phoneScreenshots/${file}`, "image/jpeg")}">`,
		),
	);
	return `<!doctype html><html><head><style>
${fonts.join("\n")}
html, body { margin: 0; width: ${WIDTH}px; height: ${HEIGHT}px; overflow: hidden; background: #0a0a0a; font-family: "Plex", sans-serif; }
.phone { position: absolute; width: 188px; height: 334px; border-radius: 14px; border: 1px solid #2c2c2e; object-fit: cover; box-shadow: 0 12px 32px rgb(0 0 0 / 0.6); }
.text { position: absolute; left: 490px; right: 28px; top: 0; bottom: 0; display: flex; flex-direction: column; justify-content: center; }
h1 { margin: 0; font-size: 46px; line-height: 1.22; font-weight: 600; letter-spacing: -0.01em; }
.title { color: #ffcc01; }
.subtitle { color: #dfdfd6; }
p { margin: 18px 0 0; font-size: 19px; line-height: 32px; color: #98989f; max-width: 470px; }
</style></head><body>
${phones.join("\n")}
<div class="text"><h1><span class="title">Open Grind</span><br><span class="subtitle">${escapeHtml(texts.subtitle)}</span></h1><p>${escapeHtml(texts.tagline)}</p></div>
</body></html>`;
}

const browser = await chromium.launch();
try {
	const page = await browser.newPage({
		viewport: { width: WIDTH, height: HEIGHT },
		deviceScaleFactor: SCALE,
	});
	for (const { store } of STORE_LOCALES) {
		await page.setContent(await html(store), { waitUntil: "load" });
		await page.evaluate(() => document.fonts.ready);
		const image = await page.screenshot({ type: "png" });
		const out = `${METADATA_DIR}${store}/images/featureGraphic.png`;
		await Bun.write(
			out,
			await sharp(image)
				.resize(WIDTH, HEIGHT, { kernel: "lanczos3" })
				.png({ compressionLevel: 9 })
				.toBuffer(),
		);
		console.log(out);
		if (store === BANNER_STORE) {
			await sharp(image).avif(AVIF).toFile(BANNER);
			console.log(BANNER);
		}
	}
} finally {
	await browser.close();
}

use std::fs;
use std::io::ErrorKind;

use resvg::tiny_skia::{Color, Pixmap, Transform};
use resvg::usvg::Tree;

use crate::vector::TILE;
use crate::{art, parse, repo, write, Preset};

const ICONS_DIR: &str = "src-tauri/gen/apple/DisguiseIcons";
const INFO_PLIST: &str = "src-tauri/Info.ios.plist";
const ICON_POINTS: u32 = 60;
const SCALES: [u32; 2] = [2, 3];
const BACKDROP: [u8; 3] = [0x0A, 0x0A, 0x0A];
const ALTERNATES_KEY: &str = "\t\t<key>CFBundleAlternateIcons</key>\n";
const PRIMARY_KEY: &str = "\t\t<key>CFBundlePrimaryIcon</key>\n";
const BLOCK_END: &str = "\n\t\t</dict>\n";

fn icon_file(preset: &Preset) -> String {
	format!("disguise-{}", preset.id)
}

fn icon(tree: &Tree, size: u32) -> Vec<u8> {
	let mut pixmap = Pixmap::new(size, size).expect("a non-empty canvas");
	let [red, green, blue] = BACKDROP;
	pixmap.fill(Color::from_rgba8(red, green, blue, 255));
	let scale = size as f32 / TILE;
	resvg::render(
		tree,
		Transform::from_scale(scale, scale),
		&mut pixmap.as_mut(),
	);
	pixmap.encode_png().expect("an in-memory PNG")
}

fn alternates(presets: &[Preset]) -> String {
	let mut block = format!("{ALTERNATES_KEY}\t\t<dict>\n");
	for preset in presets {
		block.push_str(&format!(
			"\t\t\t<key>{}</key>\n\t\t\t<dict>\n\t\t\t\t<key>CFBundleIconFiles</key>\n\t\t\t\t<array>\n\t\t\t\t\t<string>{}</string>\n\t\t\t\t</array>\n\t\t\t</dict>\n",
			preset.id,
			icon_file(preset)
		));
	}
	block.push_str("\t\t</dict>\n");
	block
}

fn with_alternates(info: &str, presets: &[Preset]) -> Result<String, String> {
	let block = alternates(presets);
	if let Some(start) = info.find(ALTERNATES_KEY) {
		let end = info[start..]
			.find(BLOCK_END)
			.map(|offset| start + offset + BLOCK_END.len())
			.ok_or("CFBundleAlternateIcons has no closing </dict>")?;
		return Ok(format!("{}{block}{}", &info[..start], &info[end..]));
	}
	let primary = info
		.find(PRIMARY_KEY)
		.ok_or("CFBundleIcons has no CFBundlePrimaryIcon")?;
	Ok(format!("{}{block}{}", &info[..primary], &info[primary..]))
}

pub fn alternate_icons(presets: &[Preset]) -> Result<(), String> {
	let dir = repo().join(ICONS_DIR);
	match fs::remove_dir_all(&dir) {
		Err(error) if error.kind() != ErrorKind::NotFound => {
			return Err(format!("{}: {error}", dir.display()));
		}
		_ => {}
	}
	let color = art().join("color");
	for preset in presets {
		let tree = parse(&color.join(format!("{}.svg", preset.id)))?;
		for scale in SCALES {
			write(
				dir.join(format!("{}@{scale}x.png", icon_file(preset))),
				icon(&tree, ICON_POINTS * scale),
			)?;
		}
	}
	let path = repo().join(INFO_PLIST);
	let info = fs::read_to_string(&path)
		.map_err(|error| format!("{}: {error}", path.display()))?;
	write(path, with_alternates(&info, presets)?)
}

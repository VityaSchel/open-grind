use std::path::Path;
use std::process::Command;

#[path = "build_disguise.rs"]
mod disguise;

const EXTENSION_SOURCE: &str = "webkit-extension/ogmedia.c";
const EXTENSION_OUTPUT: &str = "gen/webkit-extensions/libogmedia.so";
const EXTENSION_LIBRARIES: [&str; 4] = [
	"webkit2gtk-web-extension-4.1",
	"gstreamer-1.0",
	"gstreamer-base-1.0",
	"gio-unix-2.0",
];

fn main() {
	declare_demo_build();
	let custom_push = declare_push_server();
	let target_os =
		std::env::var("CARGO_CFG_TARGET_OS").expect("cargo sets the target OS");
	disguise::generate(
		Path::new(
			&std::env::var("CARGO_MANIFEST_DIR").expect("a manifest dir"),
		),
		Path::new(&std::env::var("OUT_DIR").expect("an output dir")),
		&target_os,
	);
	if target_os == "linux" {
		build_webkit_extension();
	}
	declare_bundle_identifier(&target_os, custom_push);
	tauri_build::build()
}

fn declare_demo_build() {
	println!("cargo:rustc-check-cfg=cfg(demo)");
	println!("cargo:rerun-if-env-changed=OPEN_GRIND_DEMO");
	let from_env = std::env::var("OPEN_GRIND_DEMO").as_deref() == Ok("1");
	let from_feature = std::env::var_os("CARGO_FEATURE_DEMO").is_some();
	if from_env || from_feature {
		println!("cargo:rustc-cfg=demo");
	}
}

const PUSH_SERVER_VALUES: [&str; 3] = [
	"OPEN_GRIND_PUSH_URL",
	"OPEN_GRIND_PUSH_RELAY_KEY",
	"OPEN_GRIND_PUSH_VAPID_KEY",
];

fn declare_push_server() -> bool {
	println!("cargo:rustc-check-cfg=cfg(custom_push)");
	for name in PUSH_SERVER_VALUES {
		println!("cargo:rerun-if-env-changed={name}");
	}
	let values = PUSH_SERVER_VALUES
		.map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()));
	let e2e = std::env::var_os("CARGO_FEATURE_PUSH_E2E").is_some();
	if values.iter().all(Option::is_none) && !e2e {
		return false;
	}
	let [Some(url), Some(relay_key), Some(vapid_key)] = values else {
		panic!(
			"a custom push server needs all of {}",
			PUSH_SERVER_VALUES.join(", ")
		);
	};
	let host = url
		.strip_prefix("https://")
		.map(|rest| rest.strip_suffix('/').unwrap_or(rest))
		.unwrap_or_default();
	assert!(
		!host.is_empty() && !host.contains(['/', '?', '#', '@']),
		"OPEN_GRIND_PUSH_URL must be your server's https:// origin with no path, like https://push.example.org"
	);
	assert!(
		host != "push.opengrind.org",
		"OPEN_GRIND_PUSH_URL is push.opengrind.org, which official builds already use; unset the OPEN_GRIND_PUSH_* values"
	);
	assert!(
		relay_key.len() == 130
			&& relay_key.starts_with("04")
			&& relay_key.bytes().all(|byte| byte.is_ascii_hexdigit()),
		"OPEN_GRIND_PUSH_RELAY_KEY must be the relayKey from <server>/v1/keys: 130 hex characters starting with 04"
	);
	assert!(
		vapid_key.len() == 87
			&& vapid_key.starts_with('B')
			&& vapid_key
				.bytes()
				.all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'),
		"OPEN_GRIND_PUSH_VAPID_KEY must be the vapidKey from <server>/v1/keys: 87 base64url characters starting with B"
	);
	println!("cargo:rustc-cfg=custom_push");
	true
}

const TAURI_IOS_CONF: &str = "tauri.ios.conf.json";
const OFFICIAL_BUNDLE_IDENTIFIER: &str = "org.opengrind.app";

fn declare_bundle_identifier(target_os: &str, custom_push: bool) {
	println!("cargo:rerun-if-changed={TAURI_IOS_CONF}");
	let conf: serde_json::Value = serde_json::from_slice(
		&std::fs::read(TAURI_IOS_CONF).expect("read tauri.ios.conf.json"),
	)
	.expect("parse tauri.ios.conf.json");
	let identifier = conf["identifier"]
		.as_str()
		.expect("tauri.ios.conf.json names the app's identifier");
	println!("cargo:rustc-env=OPEN_GRIND_BUNDLE_ID={identifier}");
	assert!(
		target_os != "ios" || identifier == OFFICIAL_BUNDLE_IDENTIFIER || custom_push,
		"{identifier} can't receive pushes from push.opengrind.org, which sends only to {OFFICIAL_BUNDLE_IDENTIFIER}; set OPEN_GRIND_PUSH_URL, OPEN_GRIND_PUSH_RELAY_KEY and OPEN_GRIND_PUSH_VAPID_KEY to your own push server"
	);
}

fn build_webkit_extension() {
	println!("cargo:rerun-if-changed={EXTENSION_SOURCE}");
	let pkg_config =
		std::env::var("PKG_CONFIG").unwrap_or_else(|_| "pkg-config".to_owned());
	let flags = Command::new(pkg_config)
		.args(["--cflags", "--libs"])
		.args(EXTENSION_LIBRARIES)
		.output()
		.expect("run pkg-config");
	assert!(
		flags.status.success(),
		"pkg-config cannot find {EXTENSION_LIBRARIES:?}: {}",
		String::from_utf8_lossy(&flags.stderr)
	);
	std::fs::create_dir_all("gen/webkit-extensions")
		.expect("create gen/webkit-extensions");
	let status = cc::Build::new()
		.debug(false)
		.get_compiler()
		.to_command()
		.args([
			"-shared",
			"-fPIC",
			"-O2",
			"-Wall",
			"-o",
			EXTENSION_OUTPUT,
			EXTENSION_SOURCE,
		])
		.args(String::from_utf8_lossy(&flags.stdout).split_whitespace())
		.status()
		.expect("run the C compiler");
	assert!(status.success(), "compiling {EXTENSION_SOURCE} failed");
}

const TAURI_IOS_CONF: &str = "../../tauri.ios.conf.json";

fn main() {
	println!("cargo:rerun-if-changed={TAURI_IOS_CONF}");
	let conf: serde_json::Value = serde_json::from_slice(
		&std::fs::read(TAURI_IOS_CONF).expect("read tauri.ios.conf.json"),
	)
	.expect("parse tauri.ios.conf.json");
	let identifier = conf["identifier"]
		.as_str()
		.expect("tauri.ios.conf.json names the app's identifier");
	println!("cargo:rustc-env=OPEN_GRIND_APP_GROUP=group.{identifier}");
}

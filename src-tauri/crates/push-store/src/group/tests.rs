use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicU64, Ordering};

use relay_protocol::generate_keys;

use super::*;
use crate::backends::Preference;
use crate::group_store::KeySlot;
use crate::memory::{MemoryPreferences, MemoryVault};

struct ScratchDirectory(PathBuf);

impl ScratchDirectory {
	fn new() -> ScratchDirectory {
		static NEXT: AtomicU64 = AtomicU64::new(0);
		let path = std::env::temp_dir().join(format!(
			"push-store-{}-{}",
			std::process::id(),
			NEXT.fetch_add(1, Ordering::Relaxed)
		));
		fs::create_dir_all(&path).unwrap();
		ScratchDirectory(path)
	}

	fn group_directory(&self) -> PathBuf {
		self.0.join(PUSH_KEY_DIRECTORY)
	}
}

impl Drop for ScratchDirectory {
	fn drop(&mut self) {
		fs::remove_dir_all(&self.0).ok();
	}
}

struct Backends {
	vault: MemoryVault,
	preferences: MemoryPreferences,
}

impl Backends {
	fn new() -> Backends {
		Backends {
			vault: MemoryVault::default(),
			preferences: MemoryPreferences::default(),
		}
	}

	fn group(
		&self,
		directory: PathBuf,
	) -> Group<&MemoryVault, &MemoryPreferences> {
		Group {
			vault: &self.vault,
			preferences: &self.preferences,
			directory,
		}
	}
}

#[test]
fn the_first_app_launch_writes_a_private_32_byte_push_key_and_no_temp_file() {
	let scratch = ScratchDirectory::new();
	let backends = Backends::new();

	backends
		.group(scratch.group_directory())
		.open_for_app()
		.unwrap();

	let path = scratch.group_directory().join(PUSH_KEY_FILE);
	assert_eq!(fs::read(&path).unwrap().len(), 32);
	assert_eq!(
		fs::metadata(&path).unwrap().permissions().mode() & 0o777,
		0o600
	);
	assert_eq!(fs::read_dir(scratch.group_directory()).unwrap().count(), 1);
}

#[test]
fn a_fresh_install_erases_the_push_secrets_and_values_a_previous_install_left()
{
	let scratch = ScratchDirectory::new();
	let backends = Backends::new();
	backends.vault.write("ua_key", b"left over").unwrap();
	backends.vault.write("auth", b"left over").unwrap();
	backends.vault.write("app_key", b"left over").unwrap();
	backends.preferences.put(
		"push.ledger.instance",
		Preference::Text("relay-a".to_owned()),
	);
	backends
		.preferences
		.put("unrelated", Preference::Flag(true));

	backends
		.group(scratch.group_directory())
		.open_for_app()
		.unwrap();

	assert!(backends.vault.accounts().is_empty());
	assert_eq!(
		backends.preferences.keys().into_iter().collect::<Vec<_>>(),
		["unrelated"]
	);
}

#[test]
fn a_relaunch_keeps_the_push_key_and_every_secret() {
	let scratch = ScratchDirectory::new();
	let backends = Backends::new();
	let keys = generate_keys().unwrap();
	backends
		.group(scratch.group_directory())
		.open_for_app()
		.unwrap()
		.save_ua_keys(KeySlot::Committed, &keys)
		.unwrap();
	let key_file = fs::read(scratch.group_directory().join(PUSH_KEY_FILE));

	let relaunched = backends
		.group(scratch.group_directory())
		.open_for_app()
		.unwrap();

	assert_eq!(
		fs::read(scratch.group_directory().join(PUSH_KEY_FILE)).unwrap(),
		key_file.unwrap()
	);
	assert_eq!(
		relaunched
			.ua_keys(KeySlot::Committed)
			.unwrap()
			.unwrap()
			.p256dh(),
		keys.p256dh()
	);
}

#[test]
fn a_malformed_push_key_starts_over_like_a_fresh_install() {
	let scratch = ScratchDirectory::new();
	let backends = Backends::new();
	fs::create_dir_all(scratch.group_directory()).unwrap();
	fs::write(scratch.group_directory().join(PUSH_KEY_FILE), b"short").unwrap();
	backends.vault.write("auth", b"left over").unwrap();

	backends
		.group(scratch.group_directory())
		.open_for_app()
		.unwrap();

	assert!(backends.vault.accounts().is_empty());
	assert_eq!(
		fs::read(scratch.group_directory().join(PUSH_KEY_FILE))
			.unwrap()
			.len(),
		32
	);
}

#[test]
fn the_extension_never_creates_a_key_or_erases_what_the_app_stored() {
	let scratch = ScratchDirectory::new();
	let backends = Backends::new();
	backends.vault.write("ua_key", b"sealed").unwrap();

	let opened = backends
		.group(scratch.group_directory())
		.open_for_extension()
		.unwrap();

	assert!(opened.is_none());
	assert!(!scratch.group_directory().exists());
	assert_eq!(backends.vault.item("ua_key"), Some(b"sealed".to_vec()));
}

#[test]
fn the_extension_reads_what_the_app_sealed() {
	let scratch = ScratchDirectory::new();
	let backends = Backends::new();
	let keys = generate_keys().unwrap();
	backends
		.group(scratch.group_directory())
		.open_for_app()
		.unwrap()
		.save_ua_keys(KeySlot::Committed, &keys)
		.unwrap();

	let extension = backends
		.group(scratch.group_directory())
		.open_for_extension()
		.unwrap()
		.unwrap();

	assert_eq!(
		extension
			.ua_keys(KeySlot::Committed)
			.unwrap()
			.unwrap()
			.p256dh(),
		keys.p256dh()
	);
}

#[test]
fn an_unreadable_push_key_is_unavailable_for_both_the_app_and_the_extension() {
	let scratch = ScratchDirectory::new();
	let backends = Backends::new();
	fs::create_dir_all(scratch.group_directory().join(PUSH_KEY_FILE)).unwrap();
	backends.vault.write("auth", b"kept").unwrap();

	assert!(matches!(
		backends
			.group(scratch.group_directory())
			.open_for_extension(),
		Err(Unavailable)
	));
	assert!(backends
		.group(scratch.group_directory())
		.open_for_app()
		.is_err());
	assert_eq!(backends.vault.item("auth"), Some(b"kept".to_vec()));
}

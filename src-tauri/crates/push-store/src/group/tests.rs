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
	assert_eq!(
		fs::read_dir(scratch.group_directory())
			.unwrap()
			.map(|entry| entry.unwrap().file_name().into_string().unwrap())
			.collect::<std::collections::BTreeSet<_>>(),
		std::collections::BTreeSet::from([
			PUSH_KEY_FILE.to_owned(),
			PUSH_LOCK_FILE.to_owned()
		])
	);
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

#[cfg(any(target_os = "ios", target_os = "macos"))]
fn protection_class(path: &Path) -> libc::c_int {
	use std::os::fd::AsRawFd;
	let file = File::open(path).unwrap();
	unsafe { libc::fcntl(file.as_raw_fd(), GET_PROTECTION_CLASS) }
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
#[test]
fn every_push_file_stays_readable_after_the_first_unlock_whatever_its_folder_defaults_to(
) {
	use std::os::fd::AsRawFd;
	const COMPLETE: libc::c_int = 1;
	const COMPLETE_UNTIL_FIRST_USER_AUTHENTICATION: libc::c_int = 3;
	let scratch = ScratchDirectory::new();
	let directory = scratch.group_directory();
	fs::create_dir_all(&directory).unwrap();
	let folder = File::open(&directory).unwrap();
	let set = unsafe {
		libc::fcntl(folder.as_raw_fd(), SET_PROTECTION_CLASS, COMPLETE)
	};
	assert_ne!(set, -1);

	let backends = Backends::new();
	let store = backends.group(directory.clone()).open_for_app().unwrap();
	relay_protocol::Store::edit(
		&store,
		vec![relay_protocol::Edit::PutLong {
			key: "last_check".to_owned(),
			value: 1,
		}],
	)
	.unwrap();

	for name in [PUSH_KEY_FILE, PUSH_LOCK_FILE, PUSH_LEDGER_FILE] {
		assert_eq!(
			protection_class(&directory.join(name)),
			COMPLETE_UNTIL_FIRST_USER_AUTHENTICATION,
			"{name}"
		);
	}
}

#[cfg(target_os = "macos")]
#[test]
fn a_mac_volume_without_protection_classes_still_takes_the_push_files() {
	for unsupported in [libc::ENOTSUP, libc::EOPNOTSUPP] {
		let kept = kept_readable(
			|| Err(io::Error::from_raw_os_error(unsupported)),
			|| panic!("a volume without classes has no class to set"),
		);
		assert!(kept.is_ok(), "{unsupported}");
	}
	let failed = kept_readable(
		|| Err(io::Error::from_raw_os_error(libc::EIO)),
		|| panic!("an unread class is never set"),
	);
	assert_eq!(failed.unwrap_err().raw_os_error(), Some(libc::EIO));
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
#[test]
fn a_push_file_in_another_class_is_moved_to_the_after_first_unlock_one_and_left_alone_once_there(
) {
	let set = std::cell::Cell::new(0);
	kept_readable(
		|| Ok(1),
		|| {
			set.set(set.get() + 1);
			Ok(())
		},
	)
	.unwrap();
	kept_readable(
		|| Ok(UNTIL_FIRST_UNLOCK),
		|| {
			set.set(set.get() + 1);
			Ok(())
		},
	)
	.unwrap();
	assert_eq!(set.get(), 1);
}

#[test]
fn a_damaged_ledger_is_copied_aside_where_it_cannot_be_linked() {
	let scratch = ScratchDirectory::new();
	let ledger = scratch.0.join(PUSH_LEDGER_FILE);
	let damaged = scratch.0.join(PUSH_LEDGER_DAMAGED);
	fs::write(&ledger, b"{\"values\":").unwrap();
	fs::write(&damaged, b"an earlier repair's copy").unwrap();

	kept_aside(&ledger, &damaged, |_, _| {
		Err(io::Error::from(io::ErrorKind::Unsupported))
	})
	.unwrap();

	assert_eq!(fs::read(&damaged).unwrap(), b"{\"values\":");
	assert_eq!(fs::read(&ledger).unwrap(), b"{\"values\":");
	assert_eq!(
		fs::read_dir(&scratch.0)
			.unwrap()
			.map(|entry| entry.unwrap().file_name().into_string().unwrap())
			.collect::<std::collections::BTreeSet<_>>(),
		[PUSH_LEDGER_FILE.to_owned(), PUSH_LEDGER_DAMAGED.to_owned()].into()
	);
}

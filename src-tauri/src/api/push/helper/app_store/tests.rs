use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use push_store::memory::MemoryVault;
use push_store::{PUSH_KEY_FILE, PUSH_LEDGER_FILE};
use relay_protocol::{Credential, Enrollment, Ledger, RelayCommitment, Store};

use super::*;
use crate::api::push::helper::test_support::{
	APP_KEY, FCM_TOKEN, NOW, P256DH, PROFILE,
};

const RELAY_KEY: &str = concat!(
	"04",
	"60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb6",
	"7903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299",
);

struct AppData(PathBuf);

impl AppData {
	fn new() -> AppData {
		static NEXT: AtomicU64 = AtomicU64::new(0);
		let path = std::env::temp_dir().join(format!(
			"open-grind-helper-store-{}-{}",
			std::process::id(),
			NEXT.fetch_add(1, Ordering::Relaxed)
		));
		fs::create_dir_all(&path).unwrap();
		AppData(path)
	}
}

impl Drop for AppData {
	fn drop(&mut self) {
		fs::remove_dir_all(&self.0).ok();
	}
}

fn committed(store: impl Store) {
	Ledger::new(store, || NOW)
		.commit(&RelayCommitment {
			instance: "official".to_owned(),
			relay_key_hex: RELAY_KEY.to_owned(),
			profile_id: PROFILE.to_owned(),
			fcm_token: Some(FCM_TOKEN.to_owned()),
			to: None,
			p256dh: P256DH.to_owned(),
			credential: Credential::AppKey(APP_KEY.to_owned()),
			resync_ts: NOW,
		})
		.unwrap();
}

fn helper_enrollment() -> Enrollment {
	Enrollment {
		to: None,
		p256dh: P256DH.to_owned(),
		credential: Credential::AppKey(APP_KEY.to_owned()),
	}
}

#[test]
fn the_helper_ledger_lives_in_the_app_container_and_comes_back_on_reopen() {
	let app_data = AppData::new();
	let vault = MemoryVault::default();
	committed(app_group(&vault, &app_data.0).open_for_app().unwrap());
	let directory = app_data.0.join(HELPER_DIRECTORY);
	assert!(directory.join(PUSH_KEY_FILE).is_file());
	assert!(directory.join(PUSH_LEDGER_FILE).is_file());
	let reopened = Ledger::new(
		app_group(&vault, &app_data.0).open_for_app().unwrap(),
		|| NOW,
	);
	assert_eq!(reopened.enrollment(), Some(helper_enrollment()));
	assert_eq!(reopened.fcm_token().as_deref(), Some(FCM_TOKEN));
}

#[test]
fn every_helper_secret_sits_in_the_app_keychain_under_its_own_names() {
	let app_data = AppData::new();
	let vault = MemoryVault::default();
	committed(app_group(&vault, &app_data.0).open_for_app().unwrap());
	let accounts = vault.accounts();
	assert!(!accounts.is_empty());
	for account in &accounts {
		assert!(account.starts_with(ACCOUNT_PREFIX), "{account}");
	}
	let sealed: Vec<Vec<u8>> = accounts
		.iter()
		.filter_map(|account| vault.item(account))
		.collect();
	assert!(sealed.iter().all(|item| !item
		.windows(APP_KEY.len())
		.any(|window| window == APP_KEY.as_bytes())));
}

#[test]
fn a_keychain_that_cannot_be_reached_leaves_the_helper_ledger_unopened() {
	let app_data = AppData::new();
	let vault = MemoryVault::default();
	vault.lock();
	assert!(app_group(&vault, &app_data.0).open_for_app().is_err());
}

#[test]
fn nothing_outside_the_helper_directory_is_written() {
	let app_data = AppData::new();
	fs::write(app_data.0.join("keychain.key"), b"install key").unwrap();
	let vault = MemoryVault::default();
	committed(app_group(&vault, &app_data.0).open_for_app().unwrap());
	let mut entries: Vec<String> = fs::read_dir(&app_data.0)
		.unwrap()
		.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
		.collect();
	entries.sort();
	assert_eq!(entries, ["keychain.key", HELPER_DIRECTORY]);
	assert_eq!(
		fs::read(app_data.0.join("keychain.key")).unwrap(),
		b"install key"
	);
}

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use relay_protocol::{
	damaged_ledger_edits, Edit, RelayKey, Store, UaKeys, Unwritten,
};
use zeroize::Zeroizing;

use crate::backends::{Preference, Preferences, Unavailable, Vault};
use crate::group::{GroupFile, LedgerFile};
use crate::sealing::SealingKey;
use crate::settings::PushSettings;
use crate::table::{Slot, Table};

const SHARED_PREFIX: &str = "push.";
const ENABLED: &str = "push.enabled";
const MESSAGES: &str = "push.category.messages";
const TAPS: &str = "push.category.taps";
const LANGUAGE: &str = "push.language";
const AUTH: &str = "auth";
const APP_KEY: &str = "app_key";
const UA_KEY: &str = "ua_key";
const SETUP_UA_KEY: &str = "setup_ua_key";
const ORPHANED_RECORDS: &str = "orphaned_records";
const SETUP_RELAY_KEY: &str = "setup_relay_key";
const EXPECTED_PROOF: &str = "expected_proof";
const PROOF: &str = "proof";
pub(crate) const SECRETS: [&str; 5] =
	[AUTH, APP_KEY, UA_KEY, SETUP_UA_KEY, ORPHANED_RECORDS];
const SECRET_LISTS: [&str; 1] = [ORPHANED_RECORDS];
const LIST_SEPARATOR: char = '\n';
const PRIVATE_KEY_SIZE: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySlot {
	Committed,
	Setup,
}

impl KeySlot {
	fn account(self) -> &'static str {
		match self {
			KeySlot::Committed => UA_KEY,
			KeySlot::Setup => SETUP_UA_KEY,
		}
	}
}

pub struct Setup<'a> {
	pub keys: &'a UaKeys,
	pub relay_key: &'a RelayKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Proof<'a> {
	pub p256dh: &'a str,
	pub code: &'a str,
}

pub struct GroupStore<V, P, F = GroupFile> {
	vault: V,
	preferences: P,
	sealing: SealingKey,
	file: F,
	sealing_failed: AtomicBool,
}

enum Snapshot {
	Table(Table),
	Damaged,
	Unreadable,
}

pub(crate) fn erase_shared<V: Vault, P: Preferences, F: LedgerFile>(
	vault: &V,
	preferences: &P,
	file: &F,
) -> Result<(), Unavailable> {
	let _held = file.hold()?;
	for key in preferences.keys() {
		if key.starts_with(SHARED_PREFIX) {
			preferences.remove(&key);
		}
	}
	file.remove()?;
	SECRETS.iter().try_for_each(|key| {
		Slot::BOTH
			.iter()
			.try_for_each(|slot| vault.delete(&slot.account(key)))
	})
}

impl<V: Vault, P: Preferences, F: LedgerFile> GroupStore<V, P, F> {
	pub(crate) fn new(
		vault: V,
		preferences: P,
		sealing: SealingKey,
		file: F,
	) -> GroupStore<V, P, F> {
		GroupStore {
			vault,
			preferences,
			sealing,
			file,
			sealing_failed: AtomicBool::new(false),
		}
	}

	pub fn ua_keys(
		&self,
		slot: KeySlot,
	) -> Result<Option<UaKeys>, Unavailable> {
		let Some(encoded) = self.secret(slot.account())? else {
			return Ok(None);
		};
		let Ok(bytes) = URL_SAFE_NO_PAD.decode(&*encoded).map(Zeroizing::new)
		else {
			return Ok(None);
		};
		if bytes.len() <= PRIVATE_KEY_SIZE {
			return Ok(None);
		}
		let (private_key, auth_secret) = bytes.split_at(PRIVATE_KEY_SIZE);
		Ok(UaKeys::from_parts(private_key, auth_secret))
	}

	pub fn save_ua_keys(
		&self,
		slot: KeySlot,
		keys: &UaKeys,
	) -> Result<(), Unavailable> {
		let parts = Zeroizing::new(
			[&keys.private_key()[..], &keys.auth_secret()[..]].concat(),
		);
		let encoded = Zeroizing::new(URL_SAFE_NO_PAD.encode(&*parts));
		self.transact(vec![Edit::PutString {
			key: slot.account().to_owned(),
			value: encoded.to_string(),
		}])
	}

	pub fn forget_ua_keys(&self, slot: KeySlot) -> Result<(), Unavailable> {
		self.transact(vec![Edit::Remove {
			key: slot.account().to_owned(),
		}])
	}

	pub fn promote_setup_keys(&self) -> Result<bool, Unavailable> {
		self.transaction(|store| {
			let Some(setup) = store.secret(SETUP_UA_KEY)? else {
				return Ok((Vec::new(), false));
			};
			let edits = vec![
				Edit::PutString {
					key: UA_KEY.to_owned(),
					value: setup.to_string(),
				},
				Edit::Remove {
					key: SETUP_UA_KEY.to_owned(),
				},
				Edit::Remove {
					key: SETUP_RELAY_KEY.to_owned(),
				},
			];
			Ok((edits, true))
		})
	}

	pub fn promotion(&self) -> Result<Option<Vec<Edit>>, Unavailable> {
		let Some(setup) = self.secret(SETUP_UA_KEY)? else {
			return Ok(None);
		};
		let mut edits = vec![Edit::PutString {
			key: UA_KEY.to_owned(),
			value: setup.to_string(),
		}];
		edits.extend(
			[SETUP_UA_KEY, SETUP_RELAY_KEY, EXPECTED_PROOF, PROOF]
				.into_iter()
				.map(|key| Edit::Remove {
					key: key.to_owned(),
				}),
		);
		Ok(Some(edits))
	}

	pub fn setup_relay_key(&self) -> Option<RelayKey> {
		RelayKey::from_hex(&self.string(SETUP_RELAY_KEY)?)
	}

	pub fn set_setup_relay_key(
		&self,
		key: Option<&RelayKey>,
	) -> Result<(), Unavailable> {
		let edit = match key {
			Some(key) => Edit::PutString {
				key: SETUP_RELAY_KEY.to_owned(),
				value: key.hex(),
			},
			None => Edit::Remove {
				key: SETUP_RELAY_KEY.to_owned(),
			},
		};
		self.transact(vec![edit])
	}

	pub fn settings(&self) -> PushSettings {
		let defaults = PushSettings::default();
		PushSettings {
			enabled: self.preferences.flag(ENABLED).unwrap_or(defaults.enabled),
			messages: self
				.preferences
				.flag(MESSAGES)
				.unwrap_or(defaults.messages),
			taps: self.preferences.flag(TAPS).unwrap_or(defaults.taps),
			language: self.preferences.text(LANGUAGE),
		}
	}

	pub fn save_settings(&self, settings: &PushSettings) {
		self.preferences
			.put(ENABLED, Preference::Flag(settings.enabled));
		self.preferences
			.put(MESSAGES, Preference::Flag(settings.messages));
		self.preferences.put(TAPS, Preference::Flag(settings.taps));
		match &settings.language {
			Some(language) => self
				.preferences
				.put(LANGUAGE, Preference::Text(language.clone())),
			None => self.preferences.remove(LANGUAGE),
		}
	}

	pub fn begin_setup(&self, setup: Setup<'_>) -> Result<(), Unavailable> {
		let parts = Zeroizing::new(
			[&setup.keys.private_key()[..], &setup.keys.auth_secret()[..]]
				.concat(),
		);
		let encoded = Zeroizing::new(URL_SAFE_NO_PAD.encode(&*parts));
		self.transact(vec![
			Edit::PutString {
				key: SETUP_UA_KEY.to_owned(),
				value: encoded.to_string(),
			},
			Edit::PutString {
				key: SETUP_RELAY_KEY.to_owned(),
				value: setup.relay_key.hex(),
			},
			Edit::PutString {
				key: EXPECTED_PROOF.to_owned(),
				value: setup.keys.p256dh(),
			},
			Edit::Remove {
				key: PROOF.to_owned(),
			},
		])
	}

	pub fn abandon_setup(&self) -> Result<(), Unavailable> {
		self.transact(
			[SETUP_UA_KEY, SETUP_RELAY_KEY, EXPECTED_PROOF, PROOF]
				.into_iter()
				.map(|key| Edit::Remove {
					key: key.to_owned(),
				})
				.collect(),
		)
	}

	pub fn expect_proof(&self, p256dh: &str) -> Result<(), Unavailable> {
		self.transact(vec![
			Edit::PutString {
				key: EXPECTED_PROOF.to_owned(),
				value: p256dh.to_owned(),
			},
			Edit::Remove {
				key: PROOF.to_owned(),
			},
		])
	}

	pub fn stop_expecting_proof(&self) -> Result<(), Unavailable> {
		self.transact(vec![
			Edit::Remove {
				key: EXPECTED_PROOF.to_owned(),
			},
			Edit::Remove {
				key: PROOF.to_owned(),
			},
		])
	}

	pub fn store_proof(&self, proof: Proof<'_>) -> Result<bool, Unavailable> {
		self.transaction(|store| {
			if store.string(EXPECTED_PROOF).as_deref() != Some(proof.p256dh) {
				return Ok((Vec::new(), false));
			}
			let edit = Edit::PutString {
				key: PROOF.to_owned(),
				value: proof.code.to_owned(),
			};
			Ok((vec![edit], true))
		})
	}

	pub fn take_proof(
		&self,
		p256dh: &str,
	) -> Result<Option<String>, Unavailable> {
		self.transaction(|store| {
			let code = store.string(PROOF).filter(|_| {
				store.string(EXPECTED_PROOF).as_deref() == Some(p256dh)
			});
			let edits = match code {
				Some(_) => vec![Edit::Remove {
					key: PROOF.to_owned(),
				}],
				None => Vec::new(),
			};
			Ok((edits, code))
		})
	}

	pub fn erase(&self) -> Result<(), Unavailable> {
		erase_shared(&self.vault, &self.preferences, &self.file)
	}

	fn snapshot(&self) -> Snapshot {
		match self.file.read() {
			Ok(Some(bytes)) => {
				match std::str::from_utf8(&bytes).ok().and_then(Table::decode) {
					Some(table) => Snapshot::Table(table),
					None => Snapshot::Damaged,
				}
			}
			Ok(None) => Snapshot::Table(Table::default()),
			Err(Unavailable) => Snapshot::Unreadable,
		}
	}

	fn table(&self) -> Option<Table> {
		match self.snapshot() {
			Snapshot::Table(table) => Some(table),
			Snapshot::Damaged | Snapshot::Unreadable => None,
		}
	}

	fn recover(&self) -> Result<(), Unavailable> {
		self.file.keep_damaged()?;
		self.apply_to(Table::default(), damaged_ledger_edits())?;
		for key in SECRETS {
			for slot in Slot::BOTH {
				self.vault.delete(&slot.account(key)).ok();
			}
		}
		Ok(())
	}

	fn value(&self, key: &str) -> Option<Preference> {
		self.table()?.values.remove(key)
	}

	fn slot(&self, key: &str) -> Option<Slot> {
		self.table()?.sealed.remove(key)
	}

	fn secret(
		&self,
		key: &str,
	) -> Result<Option<Zeroizing<String>>, Unavailable> {
		let Some(slot) = self.slot(key) else {
			return Ok(None);
		};
		let found = match self.sealed_in(slot, key)? {
			Some(found) => Some(found),
			None => match self.slot(key) {
				Some(slot) => self.sealed_in(slot, key)?,
				None => None,
			},
		};
		let Some((account, sealed)) = found else {
			return Ok(None);
		};
		Ok(self
			.sealing
			.open(&account, &sealed)
			.and_then(|opened| String::from_utf8(opened.to_vec()).ok())
			.map(Zeroizing::new))
	}

	fn sealed_in(
		&self,
		slot: Slot,
		key: &str,
	) -> Result<Option<(String, Vec<u8>)>, Unavailable> {
		let account = slot.account(key);
		Ok(self.vault.read(&account)?.map(|sealed| (account, sealed)))
	}

	fn transact(&self, edits: Vec<Edit>) -> Result<(), Unavailable> {
		self.transaction(|_| Ok((edits, ())))
	}

	fn transaction<T>(
		&self,
		change: impl FnOnce(&Self) -> Result<(Vec<Edit>, T), Unavailable>,
	) -> Result<T, Unavailable> {
		let _held = self.file.hold()?;
		self.sealing_failed.store(false, Ordering::SeqCst);
		match self.snapshot() {
			Snapshot::Unreadable => return Err(Unavailable),
			Snapshot::Damaged => self.recover()?,
			Snapshot::Table(_) => {}
		}
		let (edits, done) = change(self)?;
		if !edits.is_empty() {
			self.apply(edits)?;
		}
		Ok(done)
	}

	fn apply(&self, edits: Vec<Edit>) -> Result<(), Unavailable> {
		self.apply_to(self.table().ok_or(Unavailable)?, edits)
	}

	fn apply_to(
		&self,
		before: Table,
		edits: Vec<Edit>,
	) -> Result<(), Unavailable> {
		let mut after = before.clone();
		let mut touched = BTreeSet::new();
		let mut written = Vec::new();
		for edit in edits {
			match edit {
				Edit::PutString { key, value } if is_secret(&key) => {
					let slot = self.reseal(&before, &key, value.as_bytes());
					self.sealed_into(&mut after, &mut written, &key, slot)?;
					touched.insert(key);
				}
				Edit::PutStrings { key, values } if is_secret(&key) => {
					let joined = Zeroizing::new(
						values
							.into_iter()
							.collect::<Vec<_>>()
							.join(&LIST_SEPARATOR.to_string()),
					);
					let slot = self.reseal(&before, &key, joined.as_bytes());
					self.sealed_into(&mut after, &mut written, &key, slot)?;
					touched.insert(key);
				}
				Edit::Remove { key } if is_secret(&key) => {
					after.sealed.remove(&key);
					touched.insert(key);
				}
				Edit::PutString { key, value } => {
					after.values.insert(key, Preference::Text(value));
				}
				Edit::PutLong { key, value } => {
					after.values.insert(key, Preference::Number(value));
				}
				Edit::PutStrings { key, values } => {
					after.values.insert(
						key,
						Preference::List(values.into_iter().collect()),
					);
				}
				Edit::Remove { key } => {
					after.values.remove(&key);
				}
			}
		}
		if let Err(Unavailable) = self.file.replace(after.encode().as_bytes()) {
			for account in &written {
				self.vault.delete(account).ok();
			}
			return Err(Unavailable);
		}
		for key in &touched {
			for slot in Slot::BOTH {
				if after.sealed.get(key) != Some(&slot) {
					self.vault.delete(&slot.account(key)).ok();
				}
			}
		}
		Ok(())
	}

	fn reseal(
		&self,
		before: &Table,
		key: &str,
		secret: &[u8],
	) -> Result<Slot, Unavailable> {
		let slot = before
			.sealed
			.get(key)
			.map_or(Slot::Primary, |live| live.other());
		let account = slot.account(key);
		let sealed = self.sealing.seal(&account, secret).ok_or(Unavailable)?;
		self.vault.write(&account, &sealed)?;
		Ok(slot)
	}

	fn sealed_into(
		&self,
		after: &mut Table,
		written: &mut Vec<String>,
		key: &str,
		slot: Result<Slot, Unavailable>,
	) -> Result<(), Unavailable> {
		match slot {
			Ok(slot) => {
				written.push(slot.account(key));
				after.sealed.insert(key.to_owned(), slot);
				Ok(())
			}
			Err(Unavailable) => {
				self.sealing_failed.store(true, Ordering::SeqCst);
				for account in written.iter() {
					self.vault.delete(account).ok();
				}
				Err(Unavailable)
			}
		}
	}
}

fn is_secret(key: &str) -> bool {
	SECRETS.contains(&key)
}

impl<V: Vault, P: Preferences, F: LedgerFile> Store for GroupStore<V, P, F> {
	fn keys(&self) -> BTreeSet<String> {
		let Table { values, sealed } = self.table().unwrap_or_default();
		values.into_keys().chain(sealed.into_keys()).collect()
	}

	fn string(&self, key: &str) -> Option<String> {
		if is_secret(key) {
			return self
				.secret(key)
				.ok()
				.flatten()
				.map(|secret| secret.to_string());
		}
		match self.value(key)? {
			Preference::Text(text) => Some(text),
			_ => None,
		}
	}

	fn long(&self, key: &str) -> Option<i64> {
		match self.value(key)? {
			Preference::Number(number) => Some(number),
			_ => None,
		}
	}

	fn strings(&self, key: &str) -> BTreeSet<String> {
		if SECRET_LISTS.contains(&key) {
			return self
				.secret(key)
				.ok()
				.flatten()
				.map(|joined| {
					joined
						.split(LIST_SEPARATOR)
						.filter(|entry| !entry.is_empty())
						.map(str::to_owned)
						.collect()
				})
				.unwrap_or_default();
		}
		match self.value(key) {
			Some(Preference::List(list)) => list.into_iter().collect(),
			_ => BTreeSet::new(),
		}
	}

	fn contains(&self, key: &str) -> bool {
		self.table().is_some_and(|table| {
			table.values.contains_key(key) || table.sealed.contains_key(key)
		})
	}

	fn edit(&self, edits: Vec<Edit>) -> Result<(), Unwritten> {
		self.transact(edits).map_err(|Unavailable| Unwritten)
	}

	fn update<T>(
		&self,
		change: impl FnOnce(&Self) -> (Vec<Edit>, T),
	) -> Result<T, Unwritten> {
		self.transaction(|store| Ok(change(store)))
			.map_err(|Unavailable| Unwritten)
	}

	fn damaged(&self) -> bool {
		self.table().is_none()
	}

	fn sealing_failed(&self) -> bool {
		self.sealing_failed.load(Ordering::SeqCst)
	}
}

#[cfg(test)]
mod races;
#[cfg(test)]
mod tests;

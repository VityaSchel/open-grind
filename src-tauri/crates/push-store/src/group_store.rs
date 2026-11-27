use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use relay_protocol::{Edit, RelayKey, Store, UaKeys, Unwritten};
use zeroize::Zeroizing;

use crate::backends::{Preference, Preferences, Unavailable, Vault};
use crate::sealing::SealingKey;
use crate::settings::PushSettings;
use crate::table::{Slot, Table};

const SHARED_PREFIX: &str = "push.";
const LEDGER_TABLE: &str = "push.ledger";
const LEGACY_PREFIX: &str = "push.ledger.";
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
const REENROLL: &str = "reenroll";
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

pub struct GroupStore<V, P> {
	vault: V,
	preferences: P,
	sealing: SealingKey,
	sealing_failed: AtomicBool,
}

enum Snapshot {
	Table(Table),
	Legacy,
}

pub(crate) fn erase_shared<V: Vault, P: Preferences>(
	vault: &V,
	preferences: &P,
) -> Result<(), Unavailable> {
	preferences.exclusively(|| {
		for key in preferences.keys() {
			if key.starts_with(SHARED_PREFIX) {
				preferences.remove(&key);
			}
		}
		SECRETS.iter().try_for_each(|key| {
			Slot::BOTH
				.iter()
				.try_for_each(|slot| vault.delete(&slot.account(key)))
		})
	})?
}

impl<V: Vault, P: Preferences> GroupStore<V, P> {
	pub(crate) fn new(
		vault: V,
		preferences: P,
		sealing: SealingKey,
	) -> GroupStore<V, P> {
		GroupStore {
			vault,
			preferences,
			sealing,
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

	pub fn reenroll_requested(&self) -> bool {
		self.value(REENROLL).is_some()
	}

	pub fn set_reenroll_requested(
		&self,
		requested: bool,
	) -> Result<(), Unavailable> {
		let edit = if requested {
			Edit::PutLong {
				key: REENROLL.to_owned(),
				value: 1,
			}
		} else {
			Edit::Remove {
				key: REENROLL.to_owned(),
			}
		};
		self.transact(vec![edit])
	}

	pub fn erase(&self) -> Result<(), Unavailable> {
		erase_shared(&self.vault, &self.preferences)
	}

	fn snapshot(&self) -> Snapshot {
		match self.preferences.text(LEDGER_TABLE) {
			Some(text) => {
				Snapshot::Table(Table::decode(&text).unwrap_or_default())
			}
			None => Snapshot::Legacy,
		}
	}

	fn legacy_values(&self) -> BTreeMap<String, Preference> {
		self.preferences
			.keys()
			.into_iter()
			.filter_map(|key| {
				let stripped = key.strip_prefix(LEGACY_PREFIX)?.to_owned();
				Some((stripped, self.legacy_value(&key)?))
			})
			.collect()
	}

	fn legacy_value(&self, key: &str) -> Option<Preference> {
		self.preferences
			.list(key)
			.map(Preference::List)
			.or_else(|| self.preferences.text(key).map(Preference::Text))
			.or_else(|| self.preferences.number(key).map(Preference::Number))
			.or_else(|| self.preferences.flag(key).map(Preference::Flag))
	}

	fn legacy_table(&self) -> Result<Table, Unavailable> {
		let mut sealed = BTreeMap::new();
		for key in SECRETS {
			if self.vault.read(key)?.is_some() {
				sealed.insert(key.to_owned(), Slot::Primary);
			}
		}
		Ok(Table {
			values: self.legacy_values(),
			sealed,
		})
	}

	fn value(&self, key: &str) -> Option<Preference> {
		match self.snapshot() {
			Snapshot::Table(table) => table.values.get(key).cloned(),
			Snapshot::Legacy => self.legacy_value(&legacy_key(key)),
		}
	}

	fn slot(&self, key: &str) -> Option<Slot> {
		match self.snapshot() {
			Snapshot::Table(table) => table.sealed.get(key).copied(),
			Snapshot::Legacy => Some(Slot::Primary),
		}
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
		self.preferences.exclusively(|| {
			self.sealing_failed.store(false, Ordering::SeqCst);
			let (edits, done) = change(self)?;
			if !edits.is_empty() {
				self.apply(edits)?;
			}
			Ok(done)
		})?
	}

	fn apply(&self, edits: Vec<Edit>) -> Result<(), Unavailable> {
		let (before, legacy) = match self.snapshot() {
			Snapshot::Table(table) => (table, false),
			Snapshot::Legacy => (self.legacy_table()?, true),
		};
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
		self.preferences
			.put(LEDGER_TABLE, Preference::Text(after.encode()));
		if legacy {
			for key in before.values.keys() {
				self.preferences.remove(&legacy_key(key));
			}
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

fn legacy_key(key: &str) -> String {
	format!("{LEGACY_PREFIX}{key}")
}

fn is_secret(key: &str) -> bool {
	SECRETS.contains(&key)
}

impl<V: Vault, P: Preferences> Store for GroupStore<V, P> {
	fn keys(&self) -> BTreeSet<String> {
		match self.snapshot() {
			Snapshot::Table(table) => table
				.values
				.into_keys()
				.chain(table.sealed.into_keys())
				.collect(),
			Snapshot::Legacy => {
				let mut keys: BTreeSet<String> =
					self.legacy_values().into_keys().collect();
				keys.extend(
					SECRETS
						.iter()
						.filter(|key| {
							matches!(self.vault.read(key), Ok(Some(_)))
						})
						.map(|key| (*key).to_owned()),
				);
				keys
			}
		}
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
		if is_secret(key) {
			return match self.snapshot() {
				Snapshot::Table(table) => table.sealed.contains_key(key),
				Snapshot::Legacy => matches!(self.vault.read(key), Ok(Some(_))),
			};
		}
		self.value(key).is_some()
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

	fn sealing_failed(&self) -> bool {
		self.sealing_failed.load(Ordering::SeqCst)
	}
}

#[cfg(test)]
mod races;
#[cfg(test)]
mod tests;

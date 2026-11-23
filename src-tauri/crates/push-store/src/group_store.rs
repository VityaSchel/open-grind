use std::collections::BTreeSet;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use relay_protocol::{Edit, RelayKey, Store, UaKeys};
use zeroize::Zeroizing;

use crate::backends::{Preference, Preferences, Unavailable, Vault};
use crate::sealing::SealingKey;
use crate::settings::PushSettings;

const SHARED_PREFIX: &str = "push.";
const LEDGER_PREFIX: &str = "push.ledger.";
const ENABLED: &str = "push.enabled";
const MESSAGES: &str = "push.category.messages";
const TAPS: &str = "push.category.taps";
const LANGUAGE: &str = "push.language";
const AUTH: &str = "auth";
const APP_KEY: &str = "app_key";
const UA_KEY: &str = "ua_key";
const SETUP_UA_KEY: &str = "setup_ua_key";
const SETUP_RELAY_KEY: &str = "setup_relay_key";
const REENROLL: &str = "reenroll";
pub(crate) const SECRETS: [&str; 4] = [AUTH, APP_KEY, UA_KEY, SETUP_UA_KEY];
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
}

pub(crate) fn erase_shared<V: Vault, P: Preferences>(
	vault: &V,
	preferences: &P,
) -> Result<(), Unavailable> {
	for key in preferences.keys() {
		if key.starts_with(SHARED_PREFIX) {
			preferences.remove(&key);
		}
	}
	SECRETS.iter().try_for_each(|account| vault.delete(account))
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
		self.put_secret(slot.account(), encoded.as_bytes())
	}

	pub fn forget_ua_keys(&self, slot: KeySlot) -> Result<(), Unavailable> {
		self.vault.delete(slot.account())
	}

	pub fn promote_setup_keys(&self) -> Result<bool, Unavailable> {
		let Some(setup) = self.ua_keys(KeySlot::Setup)? else {
			return Ok(false);
		};
		self.save_ua_keys(KeySlot::Committed, &setup)?;
		self.forget_ua_keys(KeySlot::Setup)?;
		self.preferences.remove(&ledger_key(SETUP_RELAY_KEY));
		Ok(true)
	}

	pub fn setup_relay_key(&self) -> Option<RelayKey> {
		RelayKey::from_hex(
			&self.preferences.text(&ledger_key(SETUP_RELAY_KEY))?,
		)
	}

	pub fn set_setup_relay_key(&self, key: Option<&RelayKey>) {
		let stored = ledger_key(SETUP_RELAY_KEY);
		match key {
			Some(key) => {
				self.preferences.put(&stored, Preference::Text(key.hex()))
			}
			None => self.preferences.remove(&stored),
		}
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
		self.preferences
			.flag(&ledger_key(REENROLL))
			.unwrap_or(false)
	}

	pub fn set_reenroll_requested(&self, requested: bool) {
		let stored = ledger_key(REENROLL);
		if requested {
			self.preferences.put(&stored, Preference::Flag(true));
		} else {
			self.preferences.remove(&stored);
		}
	}

	pub fn erase(&self) -> Result<(), Unavailable> {
		erase_shared(&self.vault, &self.preferences)
	}

	fn secret(
		&self,
		account: &str,
	) -> Result<Option<Zeroizing<String>>, Unavailable> {
		let Some(sealed) = self.vault.read(account)? else {
			return Ok(None);
		};
		Ok(self
			.sealing
			.open(account, &sealed)
			.and_then(|opened| String::from_utf8(opened.to_vec()).ok())
			.map(Zeroizing::new))
	}

	fn put_secret(
		&self,
		account: &str,
		secret: &[u8],
	) -> Result<(), Unavailable> {
		let sealed = self.sealing.seal(account, secret).ok_or(Unavailable)?;
		self.vault.write(account, &sealed)
	}

	fn holds_secret(&self, account: &str) -> bool {
		matches!(self.vault.read(account), Ok(Some(_)))
	}
}

fn ledger_key(key: &str) -> String {
	format!("{LEDGER_PREFIX}{key}")
}

fn is_secret(key: &str) -> bool {
	SECRETS.contains(&key)
}

impl<V: Vault, P: Preferences> Store for GroupStore<V, P> {
	fn keys(&self) -> BTreeSet<String> {
		let mut keys: BTreeSet<String> = self
			.preferences
			.keys()
			.into_iter()
			.filter_map(|key| {
				key.strip_prefix(LEDGER_PREFIX).map(str::to_owned)
			})
			.collect();
		keys.extend(
			SECRETS
				.iter()
				.filter(|account| self.holds_secret(account))
				.map(|account| (*account).to_owned()),
		);
		keys
	}

	fn string(&self, key: &str) -> Option<String> {
		if is_secret(key) {
			return self
				.secret(key)
				.ok()
				.flatten()
				.map(|secret| secret.to_string());
		}
		self.preferences.text(&ledger_key(key))
	}

	fn long(&self, key: &str) -> Option<i64> {
		self.preferences.number(&ledger_key(key))
	}

	fn strings(&self, key: &str) -> BTreeSet<String> {
		self.preferences
			.list(&ledger_key(key))
			.unwrap_or_default()
			.into_iter()
			.collect()
	}

	fn contains(&self, key: &str) -> bool {
		if is_secret(key) {
			return self.holds_secret(key);
		}
		self.preferences.contains(&ledger_key(key))
	}

	fn edit(&self, edits: Vec<Edit>) {
		for edit in edits {
			match edit {
				Edit::PutString { key, value } if is_secret(&key) => {
					self.put_secret(&key, value.as_bytes()).ok();
				}
				Edit::Remove { key } if is_secret(&key) => {
					self.vault.delete(&key).ok();
				}
				Edit::PutString { key, value } => self
					.preferences
					.put(&ledger_key(&key), Preference::Text(value)),
				Edit::PutLong { key, value } => self
					.preferences
					.put(&ledger_key(&key), Preference::Number(value)),
				Edit::PutStrings { key, values } => self.preferences.put(
					&ledger_key(&key),
					Preference::List(values.into_iter().collect()),
				),
				Edit::Remove { key } => {
					self.preferences.remove(&ledger_key(&key));
				}
			}
		}
	}
}

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::credential::Credential;
use crate::relay_key::RelayKey;
use crate::resync_ts::clamped_resync_ts;
use crate::seen::seen_remember;

const INSTANCE: &str = "instance";
const RELAY_KEY: &str = "relay_key";
const PROFILE_ID: &str = "profile_id";
const FCM_TOKEN: &str = "fcm_token";
const DELETED_TOKEN: &str = "deleted_token";
const REGISTERED: &str = "registered";
const PENDING_DELETE: &str = "pending_delete";
const TO: &str = "to";
const P256DH: &str = "p256dh";
const AUTH: &str = "auth";
const APP_KEY: &str = "app_key";
const SECRET_KEYS: [&str; 2] = [AUTH, APP_KEY];
const LAST_RESYNC_TS: &str = "last_resync_ts";
const SEEN: &str = "seen";
const BROKEN: &str = "broken";
const SETUP_INSTANCE: &str = "setup_instance";
const ORPHANED_TOKENS: &str = "orphaned_tokens";
const ORPHANED_PROFILE: &str = "orphaned_profile";
const ORPHAN_KEYS: [&str; 2] = [ORPHANED_TOKENS, ORPHANED_PROFILE];
const SEEN_SEPARATOR: &str = ",";
const FIRST_INSTANCE: &str = "relay-a";
const SECOND_INSTANCE: &str = "relay-b";

pub trait Store {
	fn keys(&self) -> BTreeSet<String>;

	fn string(&self, key: &str) -> Option<String>;

	fn long(&self, key: &str) -> Option<i64>;

	fn strings(&self, key: &str) -> BTreeSet<String>;

	fn contains(&self, key: &str) -> bool;

	fn edit(&self, edits: Vec<Edit>);
}

impl<T: Store + ?Sized> Store for &T {
	fn keys(&self) -> BTreeSet<String> {
		(**self).keys()
	}

	fn string(&self, key: &str) -> Option<String> {
		(**self).string(key)
	}

	fn long(&self, key: &str) -> Option<i64> {
		(**self).long(key)
	}

	fn strings(&self, key: &str) -> BTreeSet<String> {
		(**self).strings(key)
	}

	fn contains(&self, key: &str) -> bool {
		(**self).contains(key)
	}

	fn edit(&self, edits: Vec<Edit>) {
		(**self).edit(edits);
	}
}

#[derive(Clone, PartialEq, Eq)]
pub enum Edit {
	PutString {
		key: String,
		value: String,
	},
	PutLong {
		key: String,
		value: i64,
	},
	PutStrings {
		key: String,
		values: BTreeSet<String>,
	},
	Remove {
		key: String,
	},
}

impl Edit {
	pub(crate) fn put_string(key: &str, value: &str) -> Edit {
		Edit::PutString {
			key: key.to_owned(),
			value: value.to_owned(),
		}
	}

	pub(crate) fn put_long(key: &str, value: i64) -> Edit {
		Edit::PutLong {
			key: key.to_owned(),
			value,
		}
	}

	fn put_strings(key: &str, values: BTreeSet<String>) -> Edit {
		Edit::PutStrings {
			key: key.to_owned(),
			values,
		}
	}

	pub(crate) fn remove(key: &str) -> Edit {
		Edit::Remove {
			key: key.to_owned(),
		}
	}
}

impl fmt::Debug for Edit {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Edit::PutString { key, value } => {
				let mut shown = formatter.debug_struct("PutString");
				shown.field("key", key);
				if SECRET_KEYS.contains(&key.as_str()) {
					shown.finish_non_exhaustive()
				} else {
					shown.field("value", value).finish()
				}
			}
			Edit::PutLong { key, value } => formatter
				.debug_struct("PutLong")
				.field("key", key)
				.field("value", value)
				.finish(),
			Edit::PutStrings { key, values } => formatter
				.debug_struct("PutStrings")
				.field("key", key)
				.field("values", values)
				.finish(),
			Edit::Remove { key } => {
				formatter.debug_struct("Remove").field("key", key).finish()
			}
		}
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RelayBreak {
	EndpointChanged,
	Unregistered,
	DistributorGone,
	RelayKeyChanged,
	AccountChanged,
}

impl RelayBreak {
	const ALL: [RelayBreak; 5] = [
		RelayBreak::EndpointChanged,
		RelayBreak::Unregistered,
		RelayBreak::DistributorGone,
		RelayBreak::RelayKeyChanged,
		RelayBreak::AccountChanged,
	];

	pub fn wire(self) -> &'static str {
		match self {
			RelayBreak::EndpointChanged => "endpoint-changed",
			RelayBreak::Unregistered => "unregistered",
			RelayBreak::DistributorGone => "distributor-gone",
			RelayBreak::RelayKeyChanged => "relay-key-changed",
			RelayBreak::AccountChanged => "account-changed",
		}
	}

	pub fn of_wire(wire: &str) -> Option<RelayBreak> {
		RelayBreak::ALL
			.into_iter()
			.find(|reason| reason.wire() == wire)
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayCommitment {
	pub instance: String,
	pub relay_key_hex: String,
	pub profile_id: String,
	pub fcm_token: String,
	pub to: Option<String>,
	pub p256dh: String,
	pub credential: Credential,
	pub resync_ts: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enrollment {
	pub to: Option<String>,
	pub p256dh: String,
	pub credential: Credential,
}

impl Credential {
	fn stored(&self) -> (&'static str, &str, &'static str) {
		match self {
			Credential::Auth(auth) => (AUTH, auth, APP_KEY),
			Credential::AppKey(app_key) => (APP_KEY, app_key, AUTH),
		}
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrphanedTokens {
	pub profile_id: String,
	pub tokens: BTreeSet<String>,
}

type Clock = Box<dyn Fn() -> i64 + Send + Sync>;

pub struct Ledger<S> {
	store: S,
	now_seconds: Clock,
	lock: Mutex<()>,
}

impl<S: Store> Ledger<S> {
	pub fn new(
		store: S,
		now_seconds: impl Fn() -> i64 + Send + Sync + 'static,
	) -> Ledger<S> {
		Ledger {
			store,
			now_seconds: Box::new(now_seconds),
			lock: Mutex::new(()),
		}
	}

	pub fn store(&self) -> &S {
		&self.store
	}

	pub fn instance(&self) -> Option<String> {
		let _guard = self.guard();
		self.store.string(INSTANCE)
	}

	pub fn relay_key(&self) -> Option<RelayKey> {
		let _guard = self.guard();
		self.pinned_key()
	}

	pub fn paired(&self) -> bool {
		let _guard = self.guard();
		self.store.string(INSTANCE).is_some() && self.pinned_key().is_some()
	}

	pub fn broken(&self) -> Option<RelayBreak> {
		let _guard = self.guard();
		self.store.string(BROKEN).map(|wire| {
			RelayBreak::of_wire(&wire).unwrap_or(RelayBreak::Unregistered)
		})
	}

	pub fn profile_id(&self) -> Option<String> {
		let _guard = self.guard();
		self.store.string(PROFILE_ID)
	}

	pub fn fcm_token(&self) -> Option<String> {
		let _guard = self.guard();
		self.store.string(FCM_TOKEN)
	}

	pub fn enrollment(&self) -> Option<Enrollment> {
		let _guard = self.guard();
		let p256dh = self.store.string(P256DH)?;
		let credential =
			match (self.store.string(AUTH), self.store.string(APP_KEY)) {
				(Some(auth), None) => Credential::Auth(auth),
				(None, Some(app_key)) => Credential::AppKey(app_key),
				_ => return None,
			};
		Some(Enrollment {
			to: self.store.string(TO),
			p256dh,
			credential,
		})
	}

	pub fn registered(&self) -> BTreeSet<String> {
		let _guard = self.guard();
		self.store.strings(REGISTERED)
	}

	pub fn pending_delete(&self) -> BTreeSet<String> {
		let _guard = self.guard();
		self.store.strings(PENDING_DELETE)
	}

	pub fn every_token(&self) -> BTreeSet<String> {
		let _guard = self.guard();
		self.undeleted_tokens()
	}

	pub fn setup_instance(&self) -> Option<String> {
		let _guard = self.guard();
		self.store.string(SETUP_INSTANCE)
	}

	pub fn next_setup_instance(&self) -> &'static str {
		let _guard = self.guard();
		if self.store.string(INSTANCE).as_deref() == Some(FIRST_INSTANCE) {
			SECOND_INSTANCE
		} else {
			FIRST_INSTANCE
		}
	}

	pub fn set_setup_instance(&self, instance: Option<&str>) {
		let _guard = self.guard();
		match instance {
			None if !self.store.contains(SETUP_INSTANCE) => {}
			None => self.store.edit(vec![Edit::remove(SETUP_INSTANCE)]),
			Some(instance) => self
				.store
				.edit(vec![Edit::put_string(SETUP_INSTANCE, instance)]),
		}
	}

	pub fn commit(&self, commitment: &RelayCommitment) -> Option<String> {
		let _guard = self.guard();
		let previous = self.store.string(INSTANCE);
		let mut retired = self.undeleted_tokens();
		retired.remove(&commitment.fcm_token);
		let resync_ts =
			clamped_resync_ts(commitment.resync_ts, (self.now_seconds)());
		let (secret_key, secret, other_secret_key) =
			commitment.credential.stored();
		self.store.edit(vec![
			Edit::put_string(INSTANCE, &commitment.instance),
			Edit::put_string(RELAY_KEY, &commitment.relay_key_hex),
			Edit::put_string(PROFILE_ID, &commitment.profile_id),
			Edit::put_string(FCM_TOKEN, &commitment.fcm_token),
			Edit::remove(DELETED_TOKEN),
			Edit::remove(REGISTERED),
			Edit::put_strings(PENDING_DELETE, retired),
			match &commitment.to {
				Some(to) => Edit::put_string(TO, to),
				None => Edit::remove(TO),
			},
			Edit::put_string(P256DH, &commitment.p256dh),
			Edit::put_string(secret_key, secret),
			Edit::remove(other_secret_key),
			Edit::put_long(LAST_RESYNC_TS, resync_ts),
			Edit::remove(SEEN),
			Edit::remove(BROKEN),
			Edit::remove(SETUP_INSTANCE),
		]);
		previous.filter(|previous| *previous != commitment.instance)
	}

	pub fn mark_broken(
		&self,
		reason: RelayBreak,
		instance: &str,
		relay_key_hex: Option<&str>,
	) {
		let _guard = self.guard();
		if self.store.string(INSTANCE).as_deref() != Some(instance)
			|| self.store.contains(BROKEN)
		{
			return;
		}
		if relay_key_hex.is_some_and(|relay_key_hex| {
			self.store.string(RELAY_KEY).as_deref() != Some(relay_key_hex)
		}) {
			return;
		}
		self.store
			.edit(vec![Edit::put_string(BROKEN, reason.wire())]);
	}

	pub fn seen_before(&self, signature_hex: &str) -> bool {
		let _guard = self.guard();
		let ring: Vec<String> = self
			.store
			.string(SEEN)
			.unwrap_or_default()
			.split(SEEN_SEPARATOR)
			.filter(|entry| !entry.is_empty())
			.map(str::to_owned)
			.collect();
		let seen = seen_remember(&ring, signature_hex);
		if !seen.repeated {
			self.store.edit(vec![Edit::put_string(
				SEEN,
				&seen.ring.join(SEEN_SEPARATOR),
			)]);
		}
		seen.repeated
	}

	pub fn accept_resync(
		&self,
		instance: &str,
		ts: i64,
		fcm_token: &str,
	) -> bool {
		let _guard = self.guard();
		if self.store.string(INSTANCE).as_deref() != Some(instance) {
			return false;
		}
		let now = (self.now_seconds)();
		let last_ts = self.store.long(LAST_RESYNC_TS).unwrap_or(0);
		if ts <= clamped_resync_ts(last_ts, now) {
			return false;
		}
		let replaced = self
			.store
			.string(FCM_TOKEN)
			.filter(|current| current != fcm_token);
		let mut registered = self.store.strings(REGISTERED);
		let mut edits = vec![
			Edit::put_string(FCM_TOKEN, fcm_token),
			Edit::put_long(LAST_RESYNC_TS, clamped_resync_ts(ts, now)),
		];
		if let Some(replaced) = replaced {
			edits.push(Edit::remove(DELETED_TOKEN));
			if registered.remove(&replaced) {
				let mut pending_delete = self.store.strings(PENDING_DELETE);
				pending_delete.insert(replaced);
				edits.push(Edit::put_strings(REGISTERED, registered));
				edits.push(Edit::put_strings(PENDING_DELETE, pending_delete));
			}
		}
		self.store.edit(edits);
		true
	}

	pub fn registration_starting(&self, token: &str) {
		let _guard = self.guard();
		if self.store.string(DELETED_TOKEN).as_deref() != Some(token) {
			return;
		}
		self.store.edit(vec![Edit::remove(DELETED_TOKEN)]);
	}

	pub fn record_registered(&self, token: &str) {
		let _guard = self.guard();
		if self.store.string(INSTANCE).is_none() {
			return;
		}
		let key = if self.store.string(FCM_TOKEN).as_deref() == Some(token) {
			REGISTERED
		} else {
			PENDING_DELETE
		};
		let mut tokens = self.store.strings(key);
		tokens.insert(token.to_owned());
		let mut edits = vec![Edit::put_strings(key, tokens)];
		edits.extend(self.without_orphan(token));
		self.store.edit(edits);
	}

	pub fn record_deleted(&self, token: &str) {
		let _guard = self.guard();
		if self.store.string(INSTANCE).is_none() {
			return;
		}
		let mut registered = self.store.strings(REGISTERED);
		registered.remove(token);
		let mut pending_delete = self.store.strings(PENDING_DELETE);
		pending_delete.remove(token);
		let mut edits = vec![
			Edit::put_strings(REGISTERED, registered),
			Edit::put_strings(PENDING_DELETE, pending_delete),
		];
		if self.store.string(FCM_TOKEN).as_deref() == Some(token) {
			edits.push(Edit::put_string(DELETED_TOKEN, token));
		}
		self.store.edit(edits);
	}

	pub fn forget(&self) -> bool {
		let _guard = self.guard();
		let pairing_keys: Vec<String> = self
			.store
			.keys()
			.into_iter()
			.filter(|key| !ORPHAN_KEYS.contains(&key.as_str()))
			.collect();
		if pairing_keys.is_empty() {
			return self.store.contains(ORPHANED_TOKENS);
		}
		let profile_id = self.store.string(PROFILE_ID);
		let undeleted = self.undeleted_tokens();
		let mut edits: Vec<Edit> =
			pairing_keys.iter().map(|key| Edit::remove(key)).collect();
		if let Some(profile_id) = profile_id.filter(|_| !undeleted.is_empty()) {
			let same_profile = self.store.string(ORPHANED_PROFILE).as_deref()
				== Some(profile_id.as_str());
			let mut orphans = if same_profile {
				self.store.strings(ORPHANED_TOKENS)
			} else {
				BTreeSet::new()
			};
			orphans.extend(undeleted);
			edits.push(Edit::put_string(ORPHANED_PROFILE, &profile_id));
			edits.push(Edit::put_strings(ORPHANED_TOKENS, orphans));
		}
		self.store.edit(edits);
		self.store.contains(ORPHANED_TOKENS)
	}

	pub fn orphans(&self) -> Option<OrphanedTokens> {
		let _guard = self.guard();
		let profile_id = self.store.string(ORPHANED_PROFILE)?;
		let tokens = self.store.strings(ORPHANED_TOKENS);
		if tokens.is_empty() {
			return None;
		}
		Some(OrphanedTokens { profile_id, tokens })
	}

	pub fn orphan_deleted(&self, token: &str) {
		let _guard = self.guard();
		if !self.store.strings(ORPHANED_TOKENS).contains(token) {
			return;
		}
		self.store.edit(self.without_orphan(token));
	}

	pub fn drop_orphans(&self, of_profile: Option<&str>) {
		let _guard = self.guard();
		if !ORPHAN_KEYS.iter().any(|key| self.store.contains(key)) {
			return;
		}
		if of_profile.is_some_and(|of_profile| {
			self.store.string(ORPHANED_PROFILE).as_deref() != Some(of_profile)
		}) {
			return;
		}
		self.store.edit(vec![
			Edit::remove(ORPHANED_TOKENS),
			Edit::remove(ORPHANED_PROFILE),
		]);
	}

	fn guard(&self) -> MutexGuard<'_, ()> {
		self.lock.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn pinned_key(&self) -> Option<RelayKey> {
		RelayKey::from_hex(&self.store.string(RELAY_KEY)?)
	}

	fn undeleted_tokens(&self) -> BTreeSet<String> {
		let deleted = self.store.string(DELETED_TOKEN);
		let mut tokens = self.store.strings(REGISTERED);
		tokens.extend(self.store.strings(PENDING_DELETE));
		if let Some(current) = self
			.store
			.string(FCM_TOKEN)
			.filter(|current| Some(current) != deleted.as_ref())
		{
			tokens.insert(current);
		}
		tokens
	}

	fn without_orphan(&self, token: &str) -> Vec<Edit> {
		let mut orphans = self.store.strings(ORPHANED_TOKENS);
		if !orphans.remove(token) {
			return Vec::new();
		}
		if orphans.is_empty() {
			vec![
				Edit::remove(ORPHANED_TOKENS),
				Edit::remove(ORPHANED_PROFILE),
			]
		} else {
			vec![Edit::put_strings(ORPHANED_TOKENS, orphans)]
		}
	}
}

#[cfg(test)]
mod tests;

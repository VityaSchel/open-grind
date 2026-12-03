use std::collections::BTreeSet;
use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::credential::Credential;
use crate::reenroll::{within_window, ReenrollRun};
use crate::registrar::RelayOutcome;
use crate::relay_key::RelayKey;
use crate::resync_ts::clamped_resync_ts;
use crate::seen::seen_remember;
use crate::stop::Stop;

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
const LAST_RESYNC_TS: &str = "last_resync_ts";
const SEEN: &str = "seen";
const BROKEN: &str = "broken";
const SETUP_INSTANCE: &str = "setup_instance";
const ORPHANED_TOKENS: &str = "orphaned_tokens";
const ORPHANED_PROFILE: &str = "orphaned_profile";
const ORPHANED_RECORDS: &str = "orphaned_records";
const UNENROLLS_BARRED: &str = "unenrolls_barred";
const STOP: &str = "stop";
const UNFINISHED_STOP: &str = "unfinished_stop";
const RETIRING: &str = "retiring";
const PAUSED: &str = "paused";
const REENROLL_NUMBER: &str = "reenroll_number";
const REENROLL_SINCE: &str = "reenroll_since";
const REENROLL_TRIES: &str = "reenroll_tries";
const LAST_CHECK: &str = "last_check";
const CHECK_PUT_OFF_UNTIL: &str = "check_put_off_until";
const STOP_RETRY_DUE: &str = "stop_retry_due";
const LANDING: &str = "landing_tokens";
const REPAIR_DROPPED_TOKENS: &str = "repair_dropped_tokens";
const LANDING_SEPARATOR: char = ' ';
pub const LANDING_SECONDS: i64 = 10 * 60;
const SECRET_KEYS: [&str; 3] = [AUTH, APP_KEY, ORPHANED_RECORDS];
const ORPHAN_KEYS: [&str; 2] = [ORPHANED_TOKENS, ORPHANED_PROFILE];
const KEPT_KEYS: [&str; 9] = [
	ORPHANED_TOKENS,
	ORPHANED_PROFILE,
	ORPHANED_RECORDS,
	UNENROLLS_BARRED,
	STOP,
	UNFINISHED_STOP,
	STOP_RETRY_DUE,
	LANDING,
	REPAIR_DROPPED_TOKENS,
];
const SEEN_SEPARATOR: &str = ",";
const RECORD_SEPARATOR: char = ':';
const FIRST_INSTANCE: &str = "relay-a";
const SECOND_INSTANCE: &str = "relay-b";
const FLAG: i64 = 1;
pub const MAX_PUT_OFF_SECONDS: i64 = 10 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unwritten;

impl fmt::Display for Unwritten {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str("the push ledger could not be written")
	}
}

impl std::error::Error for Unwritten {}

pub trait Store {
	fn keys(&self) -> BTreeSet<String>;

	fn string(&self, key: &str) -> Option<String>;

	fn long(&self, key: &str) -> Option<i64>;

	fn strings(&self, key: &str) -> BTreeSet<String>;

	fn contains(&self, key: &str) -> bool;

	fn edit(&self, edits: Vec<Edit>) -> Result<(), Unwritten>;

	fn update<T>(
		&self,
		change: impl FnOnce(&Self) -> (Vec<Edit>, T),
	) -> Result<T, Unwritten> {
		let (edits, done) = change(self);
		if !edits.is_empty() {
			self.edit(edits)?;
		}
		Ok(done)
	}

	fn damaged(&self) -> bool {
		false
	}

	fn sealing_failed(&self) -> bool {
		false
	}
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

	fn edit(&self, edits: Vec<Edit>) -> Result<(), Unwritten> {
		(**self).edit(edits)
	}

	fn update<U>(
		&self,
		change: impl FnOnce(&Self) -> (Vec<Edit>, U),
	) -> Result<U, Unwritten> {
		(**self).update(|_| change(self))
	}

	fn damaged(&self) -> bool {
		(**self).damaged()
	}

	fn sealing_failed(&self) -> bool {
		(**self).sealing_failed()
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

	pub(crate) fn put_strings(key: &str, values: BTreeSet<String>) -> Edit {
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

	pub(crate) fn key(&self) -> &str {
		match self {
			Edit::PutString { key, .. }
			| Edit::PutLong { key, .. }
			| Edit::PutStrings { key, .. }
			| Edit::Remove { key } => key,
		}
	}
}

impl fmt::Debug for Edit {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		let secret = SECRET_KEYS.contains(&self.key());
		match self {
			Edit::PutString { key, value } => {
				let mut shown = formatter.debug_struct("PutString");
				shown.field("key", key);
				if secret {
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
			Edit::PutStrings { key, values } => {
				let mut shown = formatter.debug_struct("PutStrings");
				shown.field("key", key);
				if secret {
					shown.finish_non_exhaustive()
				} else {
					shown.field("values", values).finish()
				}
			}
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
	RecordGone,
	CredentialRejected,
}

impl RelayBreak {
	const ALL: [RelayBreak; 7] = [
		RelayBreak::EndpointChanged,
		RelayBreak::Unregistered,
		RelayBreak::DistributorGone,
		RelayBreak::RelayKeyChanged,
		RelayBreak::AccountChanged,
		RelayBreak::RecordGone,
		RelayBreak::CredentialRejected,
	];

	pub fn wire(self) -> &'static str {
		match self {
			RelayBreak::EndpointChanged => "endpoint-changed",
			RelayBreak::Unregistered => "unregistered",
			RelayBreak::DistributorGone => "distributor-gone",
			RelayBreak::RelayKeyChanged => "relay-key-changed",
			RelayBreak::AccountChanged => "account-changed",
			RelayBreak::RecordGone => "record-gone",
			RelayBreak::CredentialRejected => "credential-rejected",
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
	pub fcm_token: Option<String>,
	pub to: Option<String>,
	pub p256dh: String,
	pub credential: Credential,
	pub resync_ts: i64,
}

pub struct Committing<'a> {
	pub commitment: &'a RelayCommitment,
	pub also: Vec<Edit>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enrollment {
	pub to: Option<String>,
	pub p256dh: String,
	pub credential: Credential,
}

impl Enrollment {
	pub fn record(&self) -> RelayRecord {
		RelayRecord {
			p256dh: self.p256dh.clone(),
			credential: self.credential.clone(),
		}
	}
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RelayRecord {
	pub p256dh: String,
	pub credential: Credential,
}

impl RelayRecord {
	fn entry(&self) -> String {
		let (kind, secret, _) = self.credential.stored();
		format!(
			"{}{RECORD_SEPARATOR}{kind}{RECORD_SEPARATOR}{secret}",
			self.p256dh
		)
	}

	fn of_entry(entry: &str) -> Option<RelayRecord> {
		let mut parts = entry.splitn(3, RECORD_SEPARATOR);
		let (Some(p256dh), Some(kind), Some(secret)) =
			(parts.next(), parts.next(), parts.next())
		else {
			return None;
		};
		let credential = match kind {
			AUTH => Credential::Auth(secret.to_owned()),
			APP_KEY => Credential::AppKey(secret.to_owned()),
			_ => return None,
		};
		Some(RelayRecord {
			p256dh: p256dh.to_owned(),
			credential,
		})
	}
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
pub struct RelayTarget {
	pub instance: String,
	pub profile_id: String,
	pub relay_key: RelayKey,
	pub enrollment: Enrollment,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrphanedTokens {
	pub profile_id: String,
	pub tokens: BTreeSet<String>,
}

type Clock = Box<dyn Fn() -> i64 + Send + Sync>;
type DroppedCount = Box<dyn Fn(usize) + Send + Sync>;

#[derive(Debug, Clone, Copy, Default)]
struct Dropped {
	tokens: usize,
	records: usize,
}

pub struct Ledger<S> {
	store: S,
	now_seconds: Clock,
	on_tokens_dropped: Option<DroppedCount>,
	on_records_dropped: Option<DroppedCount>,
	lock: Mutex<()>,
}

pub(crate) enum Registration {
	Skip(RelayOutcome),
	Due {
		instance: String,
		profile_id: String,
		token: String,
	},
	Paused {
		instance: String,
		profile_id: String,
		tokens: BTreeSet<String>,
	},
}

impl<S: Store> Ledger<S> {
	pub fn new(
		store: S,
		now_seconds: impl Fn() -> i64 + Send + Sync + 'static,
	) -> Ledger<S> {
		Ledger {
			store,
			now_seconds: Box::new(now_seconds),
			on_tokens_dropped: None,
			on_records_dropped: None,
			lock: Mutex::new(()),
		}
	}

	pub fn on_tokens_dropped(
		mut self,
		dropped: impl Fn(usize) + Send + Sync + 'static,
	) -> Ledger<S> {
		self.on_tokens_dropped = Some(Box::new(dropped));
		self
	}

	pub fn on_records_dropped(
		mut self,
		dropped: impl Fn(usize) + Send + Sync + 'static,
	) -> Ledger<S> {
		self.on_records_dropped = Some(Box::new(dropped));
		self
	}

	pub fn store(&self) -> &S {
		&self.store
	}

	pub(crate) fn now(&self) -> i64 {
		(self.now_seconds)()
	}

	pub fn instance(&self) -> Option<String> {
		let _guard = self.guard();
		self.store.string(INSTANCE)
	}

	pub fn relay_key(&self) -> Option<RelayKey> {
		let _guard = self.guard();
		pinned_key(&self.store)
	}

	pub fn paired(&self) -> bool {
		let _guard = self.guard();
		self.store.string(INSTANCE).is_some()
			&& pinned_key(&self.store).is_some()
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
		stored_enrollment(&self.store)
	}

	pub fn registered(&self) -> BTreeSet<String> {
		let _guard = self.guard();
		self.store.strings(REGISTERED)
	}

	pub fn pending_delete(&self) -> BTreeSet<String> {
		let _guard = self.guard();
		self.store.strings(PENDING_DELETE)
	}

	pub(crate) fn pending_delete_of(
		&self,
		profile_id: &str,
	) -> BTreeSet<String> {
		let _guard = self.guard();
		if paired_as(&self.store, Some(profile_id)) {
			self.store.strings(PENDING_DELETE)
		} else {
			BTreeSet::new()
		}
	}

	pub fn registration_due(&self) -> bool {
		let _guard = self.guard();
		if self.store.contains(PAUSED) {
			return !self.store.contains(RETIRING)
				&& !undeleted_tokens(&self.store).is_empty();
		}
		let Some(token) = self.store.string(FCM_TOKEN) else {
			return false;
		};
		!self.store.contains(RETIRING)
			&& (!self.store.strings(REGISTERED).contains(&token)
				|| !self.store.strings(PENDING_DELETE).is_empty())
	}

	pub fn every_token(&self) -> BTreeSet<String> {
		let _guard = self.guard();
		undeleted_tokens(&self.store)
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

	pub fn set_setup_instance(
		&self,
		instance: Option<&str>,
	) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.store.update(|store| {
			let edits = match instance {
				None if !store.contains(SETUP_INSTANCE) => Vec::new(),
				None => vec![Edit::remove(SETUP_INSTANCE)],
				Some(instance) => {
					vec![Edit::put_string(SETUP_INSTANCE, instance)]
				}
			};
			(edits, ())
		})
	}

	pub fn commit(
		&self,
		commitment: &RelayCommitment,
	) -> Result<Option<String>, Unwritten> {
		self.commit_with(Committing {
			commitment,
			also: Vec::new(),
		})
	}

	pub fn commit_with(
		&self,
		Committing { commitment, also }: Committing<'_>,
	) -> Result<Option<String>, Unwritten> {
		let _guard = self.guard();
		let resync_ts = clamped_resync_ts(commitment.resync_ts, self.now());
		self.store.update(|store| {
			let previous = store.string(INSTANCE);
			let mut retired = undeleted_tokens(store);
			if let Some(token) = &commitment.fcm_token {
				retired.remove(token);
			}
			let (secret_key, secret, other_secret_key) =
				commitment.credential.stored();
			let mut edits = vec![
				Edit::put_string(INSTANCE, &commitment.instance),
				Edit::put_string(RELAY_KEY, &commitment.relay_key_hex),
				Edit::put_string(PROFILE_ID, &commitment.profile_id),
				match &commitment.fcm_token {
					Some(token) => Edit::put_string(FCM_TOKEN, token),
					None => Edit::remove(FCM_TOKEN),
				},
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
				Edit::remove(UNENROLLS_BARRED),
				Edit::remove(UNFINISHED_STOP),
				Edit::remove(RETIRING),
				Edit::remove(PAUSED),
				Edit::remove(REENROLL_SINCE),
				Edit::remove(REENROLL_TRIES),
				Edit::remove(LAST_CHECK),
				Edit::remove(CHECK_PUT_OFF_UNTIL),
			];
			edits.extend(also);
			(
				edits,
				previous.filter(|previous| *previous != commitment.instance),
			)
		})
	}

	pub fn mark_broken(
		&self,
		reason: RelayBreak,
		instance: &str,
		relay_key_hex: Option<&str>,
	) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.breaking(reason, instance, relay_key_hex, None)
	}

	pub fn seen_before(&self, signature_hex: &str) -> Result<bool, Unwritten> {
		let _guard = self.guard();
		self.store.update(|store| {
			let ring: Vec<String> = store
				.string(SEEN)
				.unwrap_or_default()
				.split(SEEN_SEPARATOR)
				.filter(|entry| !entry.is_empty())
				.map(str::to_owned)
				.collect();
			let seen = seen_remember(&ring, signature_hex);
			if seen.repeated {
				return (Vec::new(), true);
			}
			(
				vec![Edit::put_string(SEEN, &seen.ring.join(SEEN_SEPARATOR))],
				false,
			)
		})
	}

	pub fn accept_resync(
		&self,
		instance: &str,
		ts: i64,
		fcm_token: &str,
	) -> Result<bool, Unwritten> {
		let _guard = self.guard();
		let now = self.now();
		self.store.update(|store| {
			if store.string(INSTANCE).as_deref() != Some(instance)
				|| is_stopping(store)
			{
				return (Vec::new(), false);
			}
			let last_ts = store.long(LAST_RESYNC_TS).unwrap_or(0);
			if ts <= clamped_resync_ts(last_ts, now) {
				return (Vec::new(), false);
			}
			let mut edits = replacing_token(store, fcm_token);
			edits.push(Edit::put_long(
				LAST_RESYNC_TS,
				clamped_resync_ts(ts, now),
			));
			(edits, true)
		})
	}

	pub fn target(&self) -> Option<RelayTarget> {
		let _guard = self.guard();
		let target = RelayTarget {
			instance: self.store.string(INSTANCE)?,
			profile_id: self.store.string(PROFILE_ID)?,
			relay_key: pinned_key(&self.store)?,
			enrollment: stored_enrollment(&self.store)?,
		};
		serving(&self.store, &target).then_some(target)
	}

	pub fn serves(&self, target: &RelayTarget) -> bool {
		let _guard = self.guard();
		serving(&self.store, target)
	}

	pub fn adopt_token(
		&self,
		target: &RelayTarget,
		fcm_token: &str,
	) -> Result<bool, Unwritten> {
		let _guard = self.guard();
		self.store.update(|store| {
			if !serving(store, target)
				|| store.string(FCM_TOKEN).as_deref() == Some(fcm_token)
			{
				return (Vec::new(), false);
			}
			(replacing_token(store, fcm_token), true)
		})
	}

	pub fn registration_starting(&self, token: &str) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.store.update(|store| {
			if store.string(DELETED_TOKEN).as_deref() != Some(token) {
				return (Vec::new(), ());
			}
			(vec![Edit::remove(DELETED_TOKEN)], ())
		})
	}

	pub(crate) fn registration(&self) -> Registration {
		let _guard = self.guard();
		self.store
			.update(|store| (Vec::new(), registration_of(store)))
			.unwrap_or(Registration::Skip(RelayOutcome::Failed))
	}

	pub(crate) fn registration_cancelled(
		&self,
		token: &str,
	) -> Result<(), Unwritten> {
		let _guard = self.guard();
		let now = self.now();
		let until = now.saturating_add(LANDING_SECONDS);
		self.store.update(|store| {
			let mut landing = landing_without(store, token, now);
			landing.insert(format!("{until}{LANDING_SEPARATOR}{token}"));
			(vec![Edit::put_strings(LANDING, landing)], ())
		})
	}

	pub(crate) fn registration_answered(
		&self,
		token: &str,
	) -> Result<(), Unwritten> {
		let _guard = self.guard();
		let now = self.now();
		self.store.update(|store| {
			let landing = landing_without(store, token, now);
			if landing == store.strings(LANDING) {
				return (Vec::new(), ());
			}
			let edit = if landing.is_empty() {
				Edit::remove(LANDING)
			} else {
				Edit::put_strings(LANDING, landing)
			};
			(vec![edit], ())
		})
	}

	pub(crate) fn landing(&self, token: &str) -> bool {
		let _guard = self.guard();
		let now = self.now();
		self.store
			.strings(LANDING)
			.iter()
			.any(|entry| landing_entry(entry, now) == Some(token))
	}

	pub fn record_registered(&self, token: &str) -> Result<(), Unwritten> {
		self.registered_as(token, None)
	}

	pub(crate) fn record_registered_of(
		&self,
		token: &str,
		profile_id: &str,
	) -> Result<(), Unwritten> {
		self.registered_as(token, Some(profile_id))
	}

	pub fn record_deleted(&self, token: &str) -> Result<(), Unwritten> {
		self.deleted_as(token, None)
	}

	pub(crate) fn record_deleted_of(
		&self,
		token: &str,
		profile_id: &str,
	) -> Result<(), Unwritten> {
		self.deleted_as(token, Some(profile_id))
	}

	pub fn forget(&self, stop: Option<Stop>) -> Result<bool, Unwritten> {
		let guard = self.guard();
		let forgetting = |sealed: bool| {
			self.store.update(|store| {
				let pairing_keys: Vec<String> = store
					.keys()
					.into_iter()
					.filter(|key| !KEPT_KEYS.contains(&key.as_str()))
					.collect();
				if pairing_keys.is_empty() {
					return (Vec::new(), Dropped::default());
				}
				let stop = stop.or_else(|| {
					store
						.string(UNFINISHED_STOP)
						.map(|wire| Stop::stored(&wire))
				});
				let profile_id = store.string(PROFILE_ID);
				let undeleted = undeleted_tokens(store);
				let enrolled = stored_enrollment(store)
					.filter(|_| {
						stop.is_none() && !store.contains(UNENROLLS_BARRED)
					})
					.map(|enrollment| enrollment.record());
				let mut edits: Vec<Edit> =
					pairing_keys.iter().map(|key| Edit::remove(key)).collect();
				if let Some(stop) = stop {
					edits.push(Edit::put_string(STOP, stop.wire()));
				}
				let mut dropped = Dropped::default();
				if let Some(profile_id) =
					profile_id.filter(|_| !undeleted.is_empty())
				{
					let mut orphans = store.strings(ORPHANED_TOKENS);
					if store.string(ORPHANED_PROFILE).as_deref()
						!= Some(profile_id.as_str())
					{
						dropped.tokens = orphans.len();
						orphans.clear();
					}
					orphans.extend(undeleted);
					edits.push(Edit::put_string(ORPHANED_PROFILE, &profile_id));
					edits.push(Edit::put_strings(ORPHANED_TOKENS, orphans));
				}
				if let Some(enrolled) = enrolled {
					if sealed {
						let mut records = store.strings(ORPHANED_RECORDS);
						records.insert(enrolled.entry());
						edits
							.push(Edit::put_strings(ORPHANED_RECORDS, records));
					} else {
						dropped.records = 1;
					}
				}
				(edits, dropped)
			})
		};
		let dropped = match forgetting(true) {
			Err(Unwritten) if self.store.sealing_failed() => forgetting(false),
			sealed => sealed,
		};
		let pending = orphans_waiting(&self.store);
		drop(guard);
		let dropped = dropped?;
		self.tokens_dropped(dropped.tokens);
		self.records_dropped(dropped.records);
		Ok(pending)
	}

	pub fn retire(&self) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.store.update(|store| {
			if !store.contains(INSTANCE) {
				return (Vec::new(), ());
			}
			(vec![Edit::put_long(RETIRING, FLAG)], ())
		})
	}

	pub fn unretire(&self) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.store.update(|store| {
			if !store.contains(RETIRING) {
				return (Vec::new(), ());
			}
			(vec![Edit::remove(RETIRING)], ())
		})
	}

	pub fn retiring(&self) -> bool {
		let _guard = self.guard();
		self.store.contains(RETIRING)
	}

	pub fn pause(&self) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.store.update(|store| {
			if !store.contains(INSTANCE) || store.contains(PAUSED) {
				return (Vec::new(), ());
			}
			(vec![Edit::put_long(PAUSED, FLAG)], ())
		})
	}

	pub fn resume(&self) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.store.update(|store| {
			if !store.contains(PAUSED) {
				return (Vec::new(), ());
			}
			(vec![Edit::remove(PAUSED)], ())
		})
	}

	pub fn paused(&self) -> bool {
		let _guard = self.guard();
		self.store.contains(PAUSED)
	}

	pub fn reenroll_run(&self) -> Option<ReenrollRun> {
		let _guard = self.guard();
		reenroll_run_of(&self.store)
	}

	pub fn active_reenroll(&self) -> Option<ReenrollRun> {
		self.reenroll_run()
			.filter(|run| within_window(run, self.now()))
	}

	pub fn begin_reenroll(&self) -> Result<(), Unwritten> {
		let _guard = self.guard();
		let now = self.now();
		self.store.update(|store| {
			if !store.contains(INSTANCE) {
				return (Vec::new(), ());
			}
			let number = store.long(REENROLL_NUMBER).unwrap_or(0);
			let edits = vec![
				Edit::put_long(REENROLL_NUMBER, number.saturating_add(1)),
				Edit::put_long(REENROLL_SINCE, now),
				Edit::put_long(REENROLL_TRIES, 0),
			];
			(edits, ())
		})
	}

	pub fn reenroll_tried(&self, run: &ReenrollRun) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.store.update(|store| {
			if reenroll_run_of(store).map(|current| current.number)
				!= Some(run.number)
			{
				return (Vec::new(), ());
			}
			let tries = run.tries.saturating_add(1);
			(vec![Edit::put_long(REENROLL_TRIES, tries)], ())
		})
	}

	pub fn end_reenroll(&self, run: &ReenrollRun) -> Result<bool, Unwritten> {
		let _guard = self.guard();
		self.store.update(|store| {
			if reenroll_run_of(store).map(|current| current.number)
				!= Some(run.number)
			{
				return (Vec::new(), false);
			}
			let edits = vec![
				Edit::remove(REENROLL_SINCE),
				Edit::remove(REENROLL_TRIES),
			];
			(edits, true)
		})
	}

	pub fn begin_stop(&self, stop: Stop) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.store
			.edit(vec![Edit::put_string(UNFINISHED_STOP, stop.wire())])
	}

	pub(crate) fn repair(&self) -> Result<(), Unwritten> {
		let guard = self.guard();
		if self.store.damaged() {
			self.store.update(|_| (Vec::new(), ()))?;
		}
		if !self.store.contains(REPAIR_DROPPED_TOKENS) {
			return Ok(());
		}
		let dropped = self.store.update(|store| {
			match store.long(REPAIR_DROPPED_TOKENS) {
				Some(dropped) => {
					(vec![Edit::remove(REPAIR_DROPPED_TOKENS)], dropped)
				}
				None => (Vec::new(), 0),
			}
		})?;
		drop(guard);
		self.tokens_dropped(usize::try_from(dropped).unwrap_or(0));
		Ok(())
	}

	pub fn unfinished_stop(&self) -> Option<Stop> {
		let _guard = self.guard();
		self.store
			.string(UNFINISHED_STOP)
			.map(|wire| Stop::stored(&wire))
	}

	pub fn end_stop(&self) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.store.edit(vec![Edit::remove(UNFINISHED_STOP)])
	}

	pub fn take_stop(&self) -> Result<Option<Stop>, Unwritten> {
		let _guard = self.guard();
		self.store.update(|store| {
			let Some(wire) = store.string(STOP) else {
				return (Vec::new(), None);
			};
			(vec![Edit::remove(STOP)], Some(Stop::stored(&wire)))
		})
	}

	pub fn stopping(&self) -> bool {
		let _guard = self.guard();
		is_stopping(&self.store)
	}

	pub fn stop_retry_due(&self) -> Option<i64> {
		let _guard = self.guard();
		self.store.long(STOP_RETRY_DUE)
	}

	pub(crate) fn replace_stop_retry(
		&self,
		due_seconds: i64,
	) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.store
			.edit(vec![Edit::put_long(STOP_RETRY_DUE, due_seconds)])
	}

	pub(crate) fn clear_stop_retry(&self) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.store.update(|store| {
			if !store.contains(STOP_RETRY_DUE) {
				return (Vec::new(), ());
			}
			(vec![Edit::remove(STOP_RETRY_DUE)], ())
		})
	}

	pub fn bar_unenrolls(&self) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.store.edit(vec![
			Edit::remove(ORPHANED_RECORDS),
			Edit::put_long(UNENROLLS_BARRED, FLAG),
		])
	}

	pub fn queue_unenroll(
		&self,
		record: &RelayRecord,
	) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.store.update(|store| {
			if store.contains(UNENROLLS_BARRED) {
				return (Vec::new(), ());
			}
			let mut queued = store.strings(ORPHANED_RECORDS);
			if !queued.insert(record.entry()) {
				return (Vec::new(), ());
			}
			(vec![Edit::put_strings(ORPHANED_RECORDS, queued)], ())
		})
	}

	pub fn orphaned_records(&self) -> BTreeSet<RelayRecord> {
		let _guard = self.guard();
		self.store
			.strings(ORPHANED_RECORDS)
			.iter()
			.filter_map(|entry| RelayRecord::of_entry(entry))
			.collect()
	}

	pub fn record_unenrolled(
		&self,
		record: &RelayRecord,
	) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.store.update(|store| {
			let mut queued = store.strings(ORPHANED_RECORDS);
			if !queued.remove(&record.entry()) {
				return (Vec::new(), ());
			}
			let edit = if queued.is_empty() {
				Edit::remove(ORPHANED_RECORDS)
			} else {
				Edit::put_strings(ORPHANED_RECORDS, queued)
			};
			(vec![edit], ())
		})
	}

	pub fn orphans_pending(&self) -> bool {
		let _guard = self.guard();
		orphans_waiting(&self.store)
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

	pub(crate) fn orphaned(&self, token: &str, profile_id: &str) -> bool {
		let _guard = self.guard();
		is_orphaned(&self.store, token, profile_id)
	}

	pub fn orphan_deleted(&self, token: &str) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.store.update(|store| {
			if !store.strings(ORPHANED_TOKENS).contains(token) {
				return (Vec::new(), ());
			}
			(without_orphan(store, token), ())
		})
	}

	pub(crate) fn orphan_deleted_of(
		&self,
		token: &str,
		profile_id: &str,
	) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.store.update(|store| {
			if !is_orphaned(store, token, profile_id) {
				return (Vec::new(), ());
			}
			(without_orphan(store, token), ())
		})
	}

	pub fn drop_orphans(
		&self,
		of_profile: Option<&str>,
	) -> Result<(), Unwritten> {
		let guard = self.guard();
		let dropped = self.store.update(|store| {
			if !ORPHAN_KEYS.iter().any(|key| store.contains(key)) {
				return (Vec::new(), 0);
			}
			if of_profile.is_some_and(|of_profile| {
				store.string(ORPHANED_PROFILE).as_deref() != Some(of_profile)
			}) {
				return (Vec::new(), 0);
			}
			(
				vec![
					Edit::remove(ORPHANED_TOKENS),
					Edit::remove(ORPHANED_PROFILE),
				],
				store.strings(ORPHANED_TOKENS).len(),
			)
		});
		drop(guard);
		self.tokens_dropped(dropped?);
		Ok(())
	}

	pub fn check_due(&self, interval_seconds: i64) -> bool {
		let _guard = self.guard();
		let since_seconds = self
			.now()
			.saturating_sub(self.store.long(LAST_CHECK).unwrap_or(0));
		since_seconds < 0 || since_seconds >= interval_seconds
	}

	pub fn put_off_check(&self, seconds: i64) -> Result<(), Unwritten> {
		let _guard = self.guard();
		let until = self.now().saturating_add(seconds.min(MAX_PUT_OFF_SECONDS));
		self.store.update(|store| {
			if !store.contains(INSTANCE) {
				return (Vec::new(), ());
			}
			(vec![Edit::put_long(CHECK_PUT_OFF_UNTIL, until)], ())
		})
	}

	pub fn check_put_off(&self) -> bool {
		let _guard = self.guard();
		let left = self
			.store
			.long(CHECK_PUT_OFF_UNTIL)
			.unwrap_or(0)
			.saturating_sub(self.now());
		(1..=MAX_PUT_OFF_SECONDS).contains(&left)
	}

	pub fn record_checked(&self) -> Result<(), Unwritten> {
		let _guard = self.guard();
		let now = self.now();
		self.store.update(|store| {
			if !store.contains(INSTANCE) {
				return (Vec::new(), ());
			}
			(
				vec![
					Edit::put_long(LAST_CHECK, now),
					Edit::remove(CHECK_PUT_OFF_UNTIL),
				],
				(),
			)
		})
	}

	pub(crate) fn break_served(
		&self,
		target: &RelayTarget,
		reason: RelayBreak,
	) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.store.update(|store| {
			if !serving(store, target) {
				return (Vec::new(), ());
			}
			(vec![Edit::put_string(BROKEN, reason.wire())], ())
		})
	}

	pub(crate) fn mark_broken_of(
		&self,
		reason: RelayBreak,
		instance: &str,
		profile_id: &str,
	) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.breaking(reason, instance, None, Some(profile_id))
	}

	fn breaking(
		&self,
		reason: RelayBreak,
		instance: &str,
		relay_key_hex: Option<&str>,
		of_profile: Option<&str>,
	) -> Result<(), Unwritten> {
		self.store.update(|store| {
			let breakable = store.string(INSTANCE).as_deref() == Some(instance)
				&& !store.contains(BROKEN)
				&& paired_as(store, of_profile)
				&& relay_key_hex.is_none_or(|relay_key_hex| {
					store.string(RELAY_KEY).as_deref() == Some(relay_key_hex)
				});
			if !breakable {
				return (Vec::new(), ());
			}
			(vec![Edit::put_string(BROKEN, reason.wire())], ())
		})
	}

	fn registered_as(
		&self,
		token: &str,
		of_profile: Option<&str>,
	) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.store.update(|store| {
			if !paired_as(store, of_profile) {
				return (Vec::new(), ());
			}
			let key = if store.string(FCM_TOKEN).as_deref() == Some(token) {
				REGISTERED
			} else {
				PENDING_DELETE
			};
			let mut tokens = store.strings(key);
			tokens.insert(token.to_owned());
			let mut edits = vec![Edit::put_strings(key, tokens)];
			edits.extend(without_orphan(store, token));
			(edits, ())
		})
	}

	fn deleted_as(
		&self,
		token: &str,
		of_profile: Option<&str>,
	) -> Result<(), Unwritten> {
		let _guard = self.guard();
		self.store.update(|store| {
			if !paired_as(store, of_profile) {
				return (Vec::new(), ());
			}
			let mut registered = store.strings(REGISTERED);
			registered.remove(token);
			let mut pending_delete = store.strings(PENDING_DELETE);
			pending_delete.remove(token);
			let mut edits = vec![
				Edit::put_strings(REGISTERED, registered),
				Edit::put_strings(PENDING_DELETE, pending_delete),
			];
			if store.string(FCM_TOKEN).as_deref() == Some(token) {
				edits.push(Edit::put_string(DELETED_TOKEN, token));
			}
			(edits, ())
		})
	}

	fn guard(&self) -> MutexGuard<'_, ()> {
		self.lock.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn tokens_dropped(&self, dropped: usize) {
		if dropped == 0 {
			return;
		}
		if let Some(on_tokens_dropped) = &self.on_tokens_dropped {
			on_tokens_dropped(dropped);
		}
	}

	fn records_dropped(&self, dropped: usize) {
		if dropped == 0 {
			return;
		}
		if let Some(on_records_dropped) = &self.on_records_dropped {
			on_records_dropped(dropped);
		}
	}

	#[cfg(test)]
	pub(crate) fn locked(&self) -> bool {
		self.lock.try_lock().is_err()
	}
}

const CARRIED_THROUGH_DAMAGE: [&str; 2] = [LANDING, STOP_RETRY_DUE];

pub fn damaged_ledger_edits<S: Store>(
	stale: Option<&S>,
	downgraded: Option<&S>,
) -> Vec<Edit> {
	let mut edits = vec![
		Edit::put_string(UNFINISHED_STOP, Stop::Damaged.wire()),
		Edit::put_string(STOP, Stop::Damaged.wire()),
		Edit::put_long(UNENROLLS_BARRED, FLAG),
	];
	if let Some(stale) = stale {
		edits.extend(
			CARRIED_THROUGH_DAMAGE
				.iter()
				.filter_map(|key| carried(stale, key)),
		);
	}
	let paired = |store: &S| {
		store
			.string(PROFILE_ID)
			.map(|profile| (profile, undeleted_tokens(store)))
	};
	let orphaned = |store: &S| {
		store
			.string(ORPHANED_PROFILE)
			.map(|profile| (profile, store.strings(ORPHANED_TOKENS)))
	};
	let candidates: Vec<(String, BTreeSet<String>)> = [
		downgraded.and_then(paired),
		stale.and_then(paired),
		downgraded.and_then(orphaned),
		stale.and_then(orphaned),
	]
	.into_iter()
	.flatten()
	.filter(|(_, tokens)| !tokens.is_empty())
	.collect();
	if let Some((profile, _)) = candidates.first() {
		let (kept, dropped): (Vec<_>, Vec<_>) = candidates
			.iter()
			.partition(|(candidate, _)| candidate == profile);
		let tokens: BTreeSet<String> = kept
			.iter()
			.flat_map(|(_, tokens)| tokens.iter().cloned())
			.collect();
		let dropped: BTreeSet<&String> = dropped
			.iter()
			.flat_map(|(_, tokens)| tokens.iter())
			.filter(|token| !tokens.contains(*token))
			.collect();
		edits.push(Edit::put_string(ORPHANED_PROFILE, profile));
		edits.push(Edit::put_strings(ORPHANED_TOKENS, tokens));
		if !dropped.is_empty() {
			edits.push(Edit::put_long(
				REPAIR_DROPPED_TOKENS,
				i64::try_from(dropped.len()).unwrap_or(i64::MAX),
			));
		}
	}
	edits
}

fn carried<S: Store>(store: &S, key: &str) -> Option<Edit> {
	if let Some(value) = store.string(key) {
		return Some(Edit::put_string(key, &value));
	}
	if let Some(value) = store.long(key) {
		return Some(Edit::put_long(key, value));
	}
	store
		.contains(key)
		.then(|| Edit::put_strings(key, store.strings(key)))
}

fn registration_of<S: Store>(store: &S) -> Registration {
	if store.contains(RETIRING) {
		return Registration::Skip(RelayOutcome::Done);
	}
	if is_stopping(store) {
		return Registration::Skip(RelayOutcome::Failed);
	}
	let (Some(instance), Some(profile_id), Some(_)) = (
		store.string(INSTANCE),
		store.string(PROFILE_ID),
		pinned_key(store),
	) else {
		return Registration::Skip(RelayOutcome::Unpaired);
	};
	if store.contains(BROKEN) {
		return Registration::Skip(RelayOutcome::Unpaired);
	}
	if store.contains(PAUSED) {
		let tokens = undeleted_tokens(store);
		if tokens.is_empty() {
			return Registration::Skip(RelayOutcome::Done);
		}
		return Registration::Paused {
			instance,
			profile_id,
			tokens,
		};
	}
	let Some(token) = store.string(FCM_TOKEN) else {
		return Registration::Skip(RelayOutcome::Done);
	};
	Registration::Due {
		instance,
		profile_id,
		token,
	}
}

fn landing_without<S: Store>(
	store: &S,
	token: &str,
	now: i64,
) -> BTreeSet<String> {
	store
		.strings(LANDING)
		.into_iter()
		.filter(|entry| {
			landing_entry(entry, now).is_some_and(|landing| landing != token)
		})
		.collect()
}

fn landing_entry(entry: &str, now: i64) -> Option<&str> {
	let (until, token) = entry.split_once(LANDING_SEPARATOR)?;
	let left = until.parse::<i64>().ok()?.saturating_sub(now);
	(0 < left && left <= LANDING_SECONDS).then_some(token)
}

fn pinned_key<S: Store>(store: &S) -> Option<RelayKey> {
	RelayKey::from_hex(&store.string(RELAY_KEY)?)
}

fn stored_enrollment<S: Store>(store: &S) -> Option<Enrollment> {
	let p256dh = store.string(P256DH)?;
	let credential = match (store.string(AUTH), store.string(APP_KEY)) {
		(Some(auth), None) => Credential::Auth(auth),
		(None, Some(app_key)) => Credential::AppKey(app_key),
		_ => return None,
	};
	Some(Enrollment {
		to: store.string(TO),
		p256dh,
		credential,
	})
}

fn paired_as<S: Store>(store: &S, of_profile: Option<&str>) -> bool {
	store.contains(INSTANCE)
		&& of_profile.is_none_or(|of_profile| {
			store.string(PROFILE_ID).as_deref() == Some(of_profile)
		})
}

fn owns<S: Store>(store: &S, target: &RelayTarget) -> bool {
	store.string(INSTANCE).as_deref() == Some(target.instance.as_str())
		&& store.string(PROFILE_ID).as_deref()
			== Some(target.profile_id.as_str())
		&& pinned_key(store).as_ref() == Some(&target.relay_key)
		&& stored_enrollment(store).as_ref() == Some(&target.enrollment)
}

fn serving<S: Store>(store: &S, target: &RelayTarget) -> bool {
	owns(store, target)
		&& !store.contains(BROKEN)
		&& !store.contains(RETIRING)
		&& !store.contains(UNFINISHED_STOP)
}

fn is_stopping<S: Store>(store: &S) -> bool {
	store.damaged() || store.contains(UNFINISHED_STOP)
}

fn orphans_waiting<S: Store>(store: &S) -> bool {
	store.contains(ORPHANED_TOKENS) || store.contains(ORPHANED_RECORDS)
}

fn is_orphaned<S: Store>(store: &S, token: &str, profile_id: &str) -> bool {
	store.string(ORPHANED_PROFILE).as_deref() == Some(profile_id)
		&& store.strings(ORPHANED_TOKENS).contains(token)
}

fn replacing_token<S: Store>(store: &S, fcm_token: &str) -> Vec<Edit> {
	let replaced = store.string(FCM_TOKEN);
	if replaced.as_deref() == Some(fcm_token) {
		return Vec::new();
	}
	let deleted = store.string(DELETED_TOKEN);
	let mut registered = store.strings(REGISTERED);
	let mut pending_delete = store.strings(PENDING_DELETE);
	if let Some(replaced) = replaced {
		registered.remove(&replaced);
		if Some(&replaced) != deleted.as_ref() {
			pending_delete.insert(replaced);
		}
	}
	pending_delete.remove(fcm_token);
	vec![
		Edit::put_string(FCM_TOKEN, fcm_token),
		Edit::remove(DELETED_TOKEN),
		Edit::put_strings(REGISTERED, registered),
		Edit::put_strings(PENDING_DELETE, pending_delete),
	]
}

fn reenroll_run_of<S: Store>(store: &S) -> Option<ReenrollRun> {
	Some(ReenrollRun {
		number: store.long(REENROLL_NUMBER).unwrap_or(0),
		since: store.long(REENROLL_SINCE)?,
		tries: store.long(REENROLL_TRIES).unwrap_or(0),
	})
}

fn undeleted_tokens<S: Store>(store: &S) -> BTreeSet<String> {
	let deleted = store.string(DELETED_TOKEN);
	let mut tokens = store.strings(REGISTERED);
	tokens.extend(store.strings(PENDING_DELETE));
	if let Some(current) = store
		.string(FCM_TOKEN)
		.filter(|current| Some(current) != deleted.as_ref())
	{
		tokens.insert(current);
	}
	tokens
}

fn without_orphan<S: Store>(store: &S, token: &str) -> Vec<Edit> {
	let mut orphans = store.strings(ORPHANED_TOKENS);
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

#[cfg(test)]
mod tests;

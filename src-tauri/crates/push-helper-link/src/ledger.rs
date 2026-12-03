use relay_protocol::{
	Credential, Enrollment, KillSwitch, Ledger, RelayCommitment, RelayKey,
	Shutdown, Stop, Store, Unwritten,
};
use serde_json::{json, Map, Value};
use zeroize::Zeroizing;

use crate::answer::{Broken, BrokenCause, EnrollmentState};
use crate::error::PairingError;
use crate::json::canonical;
use crate::key::SetupId;
use crate::link::SealedLink;
use crate::pairing::{
	ForegroundStep, HelperPairing, Lookup, PairingStatus, Received,
};
use crate::server::HelperServer;
use crate::template::NotificationTemplate;

pub const LOOKUP_INTERVAL_SECONDS: i64 = 15 * 60;
pub const LOOKUP_RETRY_SECONDS: i64 = 60;
pub const LOOKUP_LONGEST_WAIT_SECONDS: i64 = 60 * 60;
const STORED_VERSION: i64 = 1;
const VERIFICATION_STOP_CODE: &str = "open-grind:verification";
const DAMAGED_STOP_CODE: &str = "open-grind:damaged";
const OFFICIAL_INSTANCE: &str = "official";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookupAnswer {
	Ready(String),
	Registering,
	Rejected,
	Gone,
	CredentialRejected,
	Verification,
	Outdated,
	Paused,
	Transient { retry_after_seconds: Option<i64> },
}

impl LookupAnswer {
	fn passed_the_check(&self) -> bool {
		match self {
			LookupAnswer::Ready(_)
			| LookupAnswer::Registering
			| LookupAnswer::Rejected
			| LookupAnswer::Gone
			| LookupAnswer::CredentialRejected => true,
			LookupAnswer::Verification
			| LookupAnswer::Outdated
			| LookupAnswer::Paused
			| LookupAnswer::Transient { .. } => false,
		}
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenChange {
	Register,
	DeleteOrphans,
	Adopt(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
	Open(SealedLink),
	GrindrToken(TokenChange),
	Unenroll(Enrollment),
	StoppedNotice,
	OutdatedNotice,
	DamagedNotice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperView {
	Off,
	Pairing,
	Paired,
	PairAgain,
	Stopped,
	Outdated,
	Damaged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotOpened {
	NotInFront,
	HelperMissing,
	Declined,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AwaitingToken {
	enrollment: Enrollment,
	relay_key: RelayKey,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HelperLedger {
	pairing: Option<HelperPairing>,
	awaiting_token: Option<AwaitingToken>,
	next_lookup: i64,
	setup: Option<SetupId>,
	helper_missing: bool,
}

impl HelperLedger {
	pub fn new() -> HelperLedger {
		HelperLedger::default()
	}

	pub fn view(&self) -> HelperView {
		let Some(pairing) = &self.pairing else {
			return HelperView::Off;
		};
		if pairing.awaits_pairing() {
			return HelperView::Pairing;
		}
		match pairing.status() {
			PairingStatus::Pairing => HelperView::Pairing,
			PairingStatus::Registering
			| PairingStatus::Ready
			| PairingStatus::Renewing(_) => HelperView::Paired,
			PairingStatus::PairAgain(_) => HelperView::PairAgain,
			PairingStatus::Broken(Broken {
				cause: BrokenCause::Damaged,
				..
			}) => HelperView::Damaged,
			PairingStatus::Broken(_) => HelperView::Stopped,
			PairingStatus::Outdated => HelperView::Outdated,
			PairingStatus::Unpaired => HelperView::Off,
		}
	}

	pub fn helper_missing(&self) -> bool {
		self.helper_missing
	}

	pub fn note_helper_missing(&mut self, missing: bool) {
		self.helper_missing = missing && self.pairing.is_some();
	}

	pub fn renewal_not_opened(
		&mut self,
		before: &HelperLedger,
		why: NotOpened,
		now: i64,
	) {
		let (Some(pairing), Some(before)) =
			(&mut self.pairing, &before.pairing)
		else {
			return;
		};
		match why {
			NotOpened::NotInFront => {
				pairing.renewal_not_tried(before);
				self.next_lookup = now.saturating_add(LOOKUP_RETRY_SECONDS);
			}
			NotOpened::HelperMissing => {
				pairing.renewal_not_tried(before);
				self.helper_missing = true;
			}
			NotOpened::Declined => pairing.renewal_declined(before),
		}
	}

	pub fn turn_on<S: Store, D: Shutdown>(
		&mut self,
		server: HelperServer,
		template: Option<&NotificationTemplate>,
		kill_switch: &KillSwitch<'_, S, D>,
	) -> Result<Vec<Effect>, PairingError> {
		let mut effects = Vec::new();
		let setup = SetupId::generate()?;
		let link = match self
			.pairing
			.as_mut()
			.filter(|pairing| has_channel(pairing))
		{
			Some(pairing) => {
				if matches!(
					pairing.status(),
					PairingStatus::PairAgain(_)
						| PairingStatus::Broken(_)
						| PairingStatus::Outdated
				) {
					self.awaiting_token = None;
					forget_pairing(kill_switch.ledger(), &mut effects)?;
				}
				pairing.pair_again(server, template)?
			}
			None => {
				let (pairing, link) = HelperPairing::start(server, template)?;
				self.pairing = Some(pairing);
				link
			}
		};
		self.setup = Some(setup);
		effects.push(Effect::Open(link));
		Ok(effects)
	}

	pub fn stopped(&self) -> Option<Stop> {
		match self.pairing.as_ref()?.status() {
			PairingStatus::Broken(broken) => Some(broken.stop()),
			PairingStatus::Outdated => Some(Stop::Outdated),
			PairingStatus::Pairing
			| PairingStatus::Registering
			| PairingStatus::Ready
			| PairingStatus::Renewing(_)
			| PairingStatus::PairAgain(_)
			| PairingStatus::Unpaired => None,
		}
	}

	pub fn has_account(&self) -> bool {
		self.pairing
			.as_ref()
			.is_some_and(|pairing| pairing.account().is_some())
	}

	pub fn setup(&self) -> Option<SetupId> {
		let setting_up = self.awaiting_token.is_some()
			|| self
				.pairing
				.as_ref()
				.is_some_and(HelperPairing::awaits_pairing);
		self.setup.filter(|_| setting_up)
	}

	pub fn awaiting_enrollment(&self) -> Option<Enrollment> {
		self.awaiting_token
			.as_ref()
			.map(|awaiting| awaiting.enrollment.clone())
	}

	pub fn abort_setup(&mut self, aborted: SetupId) -> bool {
		if self.setup() != Some(aborted) {
			return false;
		}
		self.setup = None;
		self.awaiting_token = None;
		if let Some(pairing) = &mut self.pairing {
			pairing.cancel_pairing();
		}
		self.drop_empty_pairing();
		true
	}

	pub fn cancel(&mut self) {
		if let Some(pairing) = &mut self.pairing {
			pairing.cancel_pairing();
		}
		self.drop_empty_pairing();
	}

	pub fn turn_off<S: Store, D: Shutdown>(
		&mut self,
		kill_switch: &KillSwitch<'_, S, D>,
	) -> Result<Vec<Effect>, PairingError> {
		let relay = kill_switch.ledger();
		let mut effects = Vec::new();
		let is_stopped = matches!(
			self.view(),
			HelperView::Stopped | HelperView::Outdated | HelperView::Damaged
		);
		let enrollment = self
			.awaiting_token
			.take()
			.map(|awaiting| awaiting.enrollment)
			.or_else(|| relay.enrollment());
		forget_pairing(relay, &mut effects)?;
		if let Some(enrollment) = enrollment.filter(|_| !is_stopped) {
			effects.push(Effect::Unenroll(enrollment));
		}
		self.setup = None;
		self.helper_missing = false;
		if let Some(link) = self
			.pairing
			.take()
			.map(HelperPairing::turn_off)
			.transpose()?
			.flatten()
		{
			effects.push(Effect::Open(link));
		}
		Ok(effects)
	}

	pub fn lookup_due<S: Store>(
		&self,
		relay: &Ledger<S>,
		now: i64,
	) -> Option<Enrollment> {
		let pairing = self.pairing.as_ref()?;
		let looks_up = match pairing.status() {
			PairingStatus::Registering
			| PairingStatus::Ready
			| PairingStatus::Renewing(_)
			| PairingStatus::PairAgain(_) => true,
			PairingStatus::Pairing
			| PairingStatus::Broken(_)
			| PairingStatus::Outdated
			| PairingStatus::Unpaired => false,
		};
		let waits = (1..=LOOKUP_LONGEST_WAIT_SECONDS)
			.contains(&self.next_lookup.saturating_sub(now));
		if !looks_up || pairing.account().is_none() || waits {
			return None;
		}
		self.awaiting_token
			.as_ref()
			.map(|awaiting| awaiting.enrollment.clone())
			.or_else(|| relay.enrollment())
	}

	pub fn after_lookup<S: Store, D: Shutdown>(
		&mut self,
		answer: LookupAnswer,
		kill_switch: &KillSwitch<'_, S, D>,
		profile_id: &str,
		now: i64,
	) -> Result<Vec<Effect>, PairingError> {
		let relay = kill_switch.ledger();
		let mut effects = Vec::new();
		let Some(pairing) = self.pairing.as_mut() else {
			return Ok(effects);
		};
		self.next_lookup = now + LOOKUP_INTERVAL_SECONDS;
		if answer.passed_the_check() {
			relay.resume()?;
		}
		match answer {
			LookupAnswer::Paused => relay.pause()?,
			LookupAnswer::Transient {
				retry_after_seconds,
			} => {
				self.next_lookup = now
					+ retry_after_seconds.unwrap_or(0).clamp(
						LOOKUP_RETRY_SECONDS,
						LOOKUP_LONGEST_WAIT_SECONDS,
					);
			}
			LookupAnswer::Ready(token) => {
				pairing.foreground(
					Lookup::Enrolled(EnrollmentState::Ready),
					now,
				)?;
				match (self.awaiting_token.take(), pairing.server()) {
					(Some(awaiting), Some(server)) => {
						commit(
							relay, server, awaiting, token, profile_id, now,
						)?;
						effects
							.push(Effect::GrindrToken(TokenChange::Register));
					}
					_ if relay
						.fcm_token()
						.is_some_and(|stored| stored != token) =>
					{
						effects.push(Effect::GrindrToken(TokenChange::Adopt(
							token,
						)));
					}
					_ => {}
				}
			}
			LookupAnswer::Registering => {
				pairing.foreground(
					Lookup::Enrolled(EnrollmentState::Registering),
					now,
				)?;
			}
			LookupAnswer::Rejected | LookupAnswer::CredentialRejected => {
				if pairing.foreground(Lookup::Rejected, now)?
					== ForegroundStep::ShowPairAgain
				{
					self.awaiting_token = None;
					forget_pairing(relay, &mut effects)?;
				}
			}
			LookupAnswer::Gone => {
				if let ForegroundStep::Open(link) =
					pairing.foreground(Lookup::Gone, now)?
				{
					effects.push(Effect::Open(link));
				}
			}
			LookupAnswer::Verification => {
				pairing.stop(local_stop(Stop::Unverified, now));
				self.awaiting_token = None;
				kill_switch.fire_on(Stop::Unverified);
				effects.push(Effect::StoppedNotice);
			}
			LookupAnswer::Outdated => {
				pairing.stop_outdated();
				self.awaiting_token = None;
				kill_switch.fire_on(Stop::Outdated);
				effects.push(Effect::OutdatedNotice);
			}
		}
		Ok(effects)
	}

	pub fn receive<S: Store, D: Shutdown>(
		&mut self,
		url: &str,
		kill_switch: &KillSwitch<'_, S, D>,
		profile_id: &str,
		now: i64,
	) -> Result<Vec<Effect>, PairingError> {
		let relay = kill_switch.ledger();
		let pairing = self.pairing.as_mut().ok_or(PairingError::NotPaired)?;
		let received = pairing.receive(url, relay, now)?;
		let mut effects = Vec::new();
		match received {
			Received::Paired { paired, .. } => {
				self.next_lookup = now + LOOKUP_INTERVAL_SECONDS;
				let awaiting = AwaitingToken {
					enrollment: paired.enrollment,
					relay_key: paired.relay_key,
				};
				match (paired.fcm_token, pairing.server()) {
					(Some(token), Some(server)) => {
						self.awaiting_token = None;
						commit(
							relay, server, awaiting, token, profile_id, now,
						)?;
						effects
							.push(Effect::GrindrToken(TokenChange::Register));
					}
					_ => self.awaiting_token = Some(awaiting),
				}
			}
			Received::Broken(broken) => {
				self.awaiting_token = None;
				kill_switch.fire_on(broken.stop());
				effects.push(Effect::StoppedNotice);
			}
			Received::Refused | Received::Later => {}
			Received::Unpaired { orphaned_tokens } => {
				self.awaiting_token = None;
				if orphaned_tokens {
					effects
						.push(Effect::GrindrToken(TokenChange::DeleteOrphans));
				}
				self.drop_empty_pairing();
			}
		}
		Ok(effects)
	}

	pub fn stopped_by(&mut self, stop: Stop, now: i64) -> Vec<Effect> {
		let Some(pairing) = self.pairing.as_mut().filter(|pairing| {
			pairing.account().is_some()
				&& !matches!(
					pairing.status(),
					PairingStatus::Broken(_) | PairingStatus::Outdated
				)
		}) else {
			return Vec::new();
		};
		self.awaiting_token = None;
		match stop {
			Stop::Outdated => {
				pairing.stop_outdated();
				vec![Effect::OutdatedNotice]
			}
			Stop::Unverified => {
				pairing.stop(local_stop(stop, now));
				vec![Effect::StoppedNotice]
			}
			Stop::Damaged => {
				pairing.stop(local_stop(stop, now));
				vec![Effect::DamagedNotice]
			}
		}
	}

	pub fn to_stored(&self) -> Zeroizing<Vec<u8>> {
		let mut members = Map::new();
		members.insert("v".to_owned(), json!(STORED_VERSION));
		members.insert("nextLookup".to_owned(), json!(self.next_lookup));
		if let Some(setup) = self.setup {
			members.insert("setup".to_owned(), json!(setup.wire()));
		}
		if self.helper_missing {
			members.insert("helperMissing".to_owned(), json!(true));
		}
		if let Some(pairing) = &self.pairing {
			members.insert("pairing".to_owned(), pairing.stored());
		}
		if let Some((awaiting, Credential::AppKey(app_key))) = self
			.awaiting_token
			.as_ref()
			.map(|awaiting| (awaiting, &awaiting.enrollment.credential))
		{
			members.insert(
				"awaitingToken".to_owned(),
				json!({
					"p256dh": awaiting.enrollment.p256dh,
					"appKey": app_key,
					"relayKey": awaiting.relay_key.hex(),
				}),
			);
		}
		Zeroizing::new(canonical(&Value::Object(members)))
	}

	pub fn from_stored(bytes: &[u8]) -> Result<HelperLedger, PairingError> {
		let root: Value =
			serde_json::from_slice(bytes).map_err(|_| PairingError::Stored)?;
		if root.get("v").and_then(Value::as_i64) != Some(STORED_VERSION) {
			return Err(PairingError::Stored);
		}
		let next_lookup = root
			.get("nextLookup")
			.and_then(Value::as_i64)
			.ok_or(PairingError::Stored)?;
		let pairing = root
			.get("pairing")
			.map(HelperPairing::from_stored)
			.transpose()?;
		let awaiting_token =
			root.get("awaitingToken").map(awaiting_of).transpose()?;
		let setup = root
			.get("setup")
			.map(|setup| {
				setup
					.as_str()
					.and_then(SetupId::of_wire)
					.ok_or(PairingError::Stored)
			})
			.transpose()?;
		let helper_missing =
			root.get("helperMissing").and_then(Value::as_bool) == Some(true);
		Ok(HelperLedger {
			pairing,
			awaiting_token,
			next_lookup,
			setup,
			helper_missing,
		})
	}

	fn drop_empty_pairing(&mut self) {
		if self
			.pairing
			.as_ref()
			.is_some_and(|pairing| !has_channel(pairing))
		{
			self.pairing = None;
			self.setup = None;
			self.helper_missing = false;
		}
	}
}

fn has_channel(pairing: &HelperPairing) -> bool {
	pairing.account().is_some() || pairing.awaits_pairing()
}

fn forget_pairing<S: Store>(
	relay: &Ledger<S>,
	effects: &mut Vec<Effect>,
) -> Result<(), Unwritten> {
	if relay.forget(None)? {
		effects.push(Effect::GrindrToken(TokenChange::DeleteOrphans));
	}
	Ok(())
}

fn local_stop(stop: Stop, now: i64) -> Broken {
	let (cause, code) = match stop {
		Stop::Damaged => (BrokenCause::Damaged, DAMAGED_STOP_CODE),
		Stop::Unverified | Stop::Outdated => {
			(BrokenCause::Verification, VERIFICATION_STOP_CODE)
		}
	};
	Broken {
		cause,
		code: code.to_owned(),
		ts: now,
	}
}

fn commit<S: Store>(
	relay: &Ledger<S>,
	server: &HelperServer,
	awaiting: AwaitingToken,
	fcm_token: String,
	profile_id: &str,
	now: i64,
) -> Result<(), Unwritten> {
	relay.commit(&RelayCommitment {
		instance: match server {
			HelperServer::Official => OFFICIAL_INSTANCE.to_owned(),
			HelperServer::Custom(custom) => custom.url().to_owned(),
		},
		relay_key_hex: awaiting.relay_key.hex(),
		profile_id: profile_id.to_owned(),
		fcm_token: Some(fcm_token),
		to: awaiting.enrollment.to,
		p256dh: awaiting.enrollment.p256dh,
		credential: awaiting.enrollment.credential,
		resync_ts: now,
	})?;
	Ok(())
}

fn awaiting_of(value: &Value) -> Result<AwaitingToken, PairingError> {
	let text = |name: &str| {
		value
			.get(name)
			.and_then(Value::as_str)
			.map(str::to_owned)
			.ok_or(PairingError::Stored)
	};
	let relay_key =
		RelayKey::from_hex(&text("relayKey")?).ok_or(PairingError::Stored)?;
	Ok(AwaitingToken {
		enrollment: Enrollment {
			to: None,
			p256dh: text("p256dh")?,
			credential: Credential::AppKey(text("appKey")?),
		},
		relay_key,
	})
}

#[cfg(test)]
mod tests;

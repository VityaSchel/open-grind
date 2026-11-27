use relay_protocol::{
	Credential, Enrollment, Ledger, RelayCommitment, RelayKey, Stop, Store,
	Unwritten,
};
use serde_json::{json, Map, Value};
use zeroize::Zeroizing;

use crate::answer::{Broken, BrokenCause, EnrollmentState};
use crate::error::PairingError;
use crate::json::canonical;
use crate::link::SealedLink;
use crate::pairing::{
	ForegroundStep, HelperPairing, Lookup, PairingStatus, Received,
};
use crate::server::HelperServer;
use crate::template::NotificationTemplate;

pub const LOOKUP_INTERVAL_SECONDS: i64 = 15 * 60;
pub const LOOKUP_RETRY_SECONDS: i64 = 60;
const STORED_VERSION: i64 = 1;
const LOCAL_STOP_CODE: &str = "open-grind:verification";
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
	Transient { retry_after_seconds: Option<i64> },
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperView {
	Off,
	Pairing,
	Paired,
	PairAgain,
	Stopped,
	Outdated,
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
			| PairingStatus::Renewing { .. } => HelperView::Paired,
			PairingStatus::PairAgain(_) => HelperView::PairAgain,
			PairingStatus::Broken(_) => HelperView::Stopped,
			PairingStatus::Outdated => HelperView::Outdated,
			PairingStatus::Unpaired => HelperView::Off,
		}
	}

	pub fn turn_on<S: Store>(
		&mut self,
		server: HelperServer,
		template: Option<&NotificationTemplate>,
		relay: &Ledger<S>,
	) -> Result<Vec<Effect>, PairingError> {
		let mut effects = Vec::new();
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
					forget_relay(relay, None, &mut effects)?;
				}
				pairing.pair_again(server, template)?
			}
			None => {
				let (pairing, link) = HelperPairing::start(server, template)?;
				self.pairing = Some(pairing);
				link
			}
		};
		effects.push(Effect::Open(link));
		Ok(effects)
	}

	pub fn cancel(&mut self) {
		if let Some(pairing) = &mut self.pairing {
			pairing.cancel_pairing();
		}
		self.drop_empty_pairing();
	}

	pub fn turn_off<S: Store>(
		&mut self,
		relay: &Ledger<S>,
	) -> Result<Vec<Effect>, PairingError> {
		let mut effects = Vec::new();
		let is_stopped =
			matches!(self.view(), HelperView::Stopped | HelperView::Outdated);
		let enrollment = self
			.awaiting_token
			.take()
			.map(|awaiting| awaiting.enrollment)
			.or_else(|| relay.enrollment());
		forget_relay(relay, None, &mut effects)?;
		if let Some(enrollment) = enrollment.filter(|_| !is_stopped) {
			effects.push(Effect::Unenroll(enrollment));
		}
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
			| PairingStatus::Renewing { .. }
			| PairingStatus::PairAgain(_) => true,
			PairingStatus::Pairing
			| PairingStatus::Broken(_)
			| PairingStatus::Outdated
			| PairingStatus::Unpaired => false,
		};
		if !looks_up || pairing.account().is_none() || now < self.next_lookup {
			return None;
		}
		self.awaiting_token
			.as_ref()
			.map(|awaiting| awaiting.enrollment.clone())
			.or_else(|| relay.enrollment())
	}

	pub fn after_lookup<S: Store>(
		&mut self,
		answer: LookupAnswer,
		relay: &Ledger<S>,
		profile_id: &str,
		now: i64,
	) -> Result<Vec<Effect>, PairingError> {
		let mut effects = Vec::new();
		let Some(pairing) = self.pairing.as_mut() else {
			return Ok(effects);
		};
		self.next_lookup = now + LOOKUP_INTERVAL_SECONDS;
		match answer {
			LookupAnswer::Transient {
				retry_after_seconds,
			} => {
				self.next_lookup = now
					+ retry_after_seconds
						.unwrap_or(0)
						.max(LOOKUP_RETRY_SECONDS);
			}
			LookupAnswer::Ready(token) => {
				pairing.foreground(Lookup::Enrolled(EnrollmentState::Ready))?;
				match (self.awaiting_token.take(), pairing.server()) {
					(Some(awaiting), Some(server)) => {
						commit(
							relay, server, awaiting, token, profile_id, now,
						)?;
						effects
							.push(Effect::GrindrToken(TokenChange::Register));
					}
					_ if relay.fcm_token().as_deref()
						!= Some(token.as_str()) =>
					{
						effects.push(Effect::GrindrToken(TokenChange::Adopt(
							token,
						)));
					}
					_ => {}
				}
			}
			LookupAnswer::Registering => {
				pairing.foreground(Lookup::Enrolled(
					EnrollmentState::Registering,
				))?;
			}
			LookupAnswer::Rejected | LookupAnswer::CredentialRejected => {
				if pairing.foreground(Lookup::Rejected)?
					== ForegroundStep::ShowPairAgain
				{
					self.awaiting_token = None;
					forget_relay(relay, None, &mut effects)?;
				}
			}
			LookupAnswer::Gone => {
				if let ForegroundStep::Open(link) =
					pairing.foreground(Lookup::Gone)?
				{
					effects.push(Effect::Open(link));
				}
			}
			LookupAnswer::Verification => {
				pairing.stop(Broken {
					cause: BrokenCause::Verification,
					code: LOCAL_STOP_CODE.to_owned(),
					ts: now,
				});
				self.awaiting_token = None;
				forget_relay(relay, Some(Stop::Unverified), &mut effects)?;
				effects.push(Effect::StoppedNotice);
			}
			LookupAnswer::Outdated => {
				pairing.stop_outdated();
				self.awaiting_token = None;
				forget_relay(relay, Some(Stop::Outdated), &mut effects)?;
				effects.push(Effect::OutdatedNotice);
			}
		}
		Ok(effects)
	}

	pub fn receive<S: Store>(
		&mut self,
		url: &str,
		relay: &Ledger<S>,
		profile_id: &str,
		now: i64,
	) -> Result<Vec<Effect>, PairingError> {
		let pairing = self.pairing.as_mut().ok_or(PairingError::NotPaired)?;
		let received = pairing.receive(url, relay)?;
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
				forget_relay(relay, Some(broken.stop()), &mut effects)?;
				effects.push(Effect::StoppedNotice);
			}
			Received::Refused => {}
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

	pub fn to_stored(&self) -> Zeroizing<Vec<u8>> {
		let mut members = Map::new();
		members.insert("v".to_owned(), json!(STORED_VERSION));
		members.insert("nextLookup".to_owned(), json!(self.next_lookup));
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
		Ok(HelperLedger {
			pairing,
			awaiting_token,
			next_lookup,
		})
	}

	fn drop_empty_pairing(&mut self) {
		if self
			.pairing
			.as_ref()
			.is_some_and(|pairing| !has_channel(pairing))
		{
			self.pairing = None;
		}
	}
}

fn has_channel(pairing: &HelperPairing) -> bool {
	pairing.account().is_some() || pairing.awaits_pairing()
}

fn forget_relay<S: Store>(
	relay: &Ledger<S>,
	stop: Option<Stop>,
	effects: &mut Vec<Effect>,
) -> Result<(), Unwritten> {
	if relay.forget(stop)? {
		effects.push(Effect::GrindrToken(TokenChange::DeleteOrphans));
	}
	Ok(())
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

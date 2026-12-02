use std::slice;

use relay_protocol::{Ledger, Store};

use crate::answer::{
	read_answer, AnswerMessage, Broken, EnrollmentState, Paired,
};
use crate::counter::{InboundCounter, OutboundCounter};
use crate::error::PairingError;
use crate::key::{AccountTag, PairingKey};
use crate::link::SealedLink;
use crate::outbound::{forget_link, pair_link, renew_link, template_link};
use crate::server::HelperServer;
use crate::template::NotificationTemplate;

pub use renewal::{Renewal, Unanswered};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingStatus {
	Pairing,
	Registering,
	Ready,
	Renewing(Renewal),
	PairAgain(PairAgainReason),
	Broken(Broken),
	Outdated,
	Unpaired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairAgainReason {
	Refused,
	Unanswered,
	Rejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairedOrigin {
	FirstPairing,
	Replacement,
	Renewal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Received {
	Paired {
		paired: Paired,
		origin: PairedOrigin,
	},
	Broken(Broken),
	Refused,
	Later,
	Unpaired {
		orphaned_tokens: bool,
	},
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lookup {
	Enrolled(EnrollmentState),
	Rejected,
	Gone,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForegroundStep {
	Nothing,
	Open(SealedLink),
	ShowPairAgain,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Channel {
	key: PairingKey,
	account: AccountTag,
	server: HelperServer,
	sent: OutboundCounter,
	received: InboundCounter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
	Pending,
	Current,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperPairing {
	current: Option<Channel>,
	pending: Option<Channel>,
	status: PairingStatus,
}

impl HelperPairing {
	pub fn start(
		server: HelperServer,
		template: Option<&NotificationTemplate>,
	) -> Result<(HelperPairing, SealedLink), PairingError> {
		let (pending, link) = Channel::paired_with(server, template)?;
		let pairing = HelperPairing {
			current: None,
			pending: Some(pending),
			status: PairingStatus::Pairing,
		};
		Ok((pairing, link))
	}

	pub fn pair_again(
		&mut self,
		server: HelperServer,
		template: Option<&NotificationTemplate>,
	) -> Result<SealedLink, PairingError> {
		let (pending, link) = Channel::paired_with(server, template)?;
		self.pending = Some(pending);
		if self.current.is_none() {
			self.status = PairingStatus::Pairing;
		}
		Ok(link)
	}

	pub fn status(&self) -> &PairingStatus {
		&self.status
	}

	pub fn account(&self) -> Option<&AccountTag> {
		self.current.as_ref().map(|current| &current.account)
	}

	pub fn server(&self) -> Option<&HelperServer> {
		self.current.as_ref().map(|current| &current.server)
	}

	pub fn awaits_pairing(&self) -> bool {
		self.pending.is_some()
	}

	pub fn receive<S: Store>(
		&mut self,
		url: &str,
		relay: &Ledger<S>,
		now: i64,
	) -> Result<Received, PairingError> {
		let candidates: Vec<(Slot, &PairingKey)> = [
			(Slot::Pending, self.pending.as_ref()),
			(Slot::Current, self.current.as_ref()),
		]
		.into_iter()
		.filter_map(|(slot, channel)| {
			channel.map(|channel| (slot, &channel.key))
		})
		.collect();
		let keys: Vec<&PairingKey> =
			candidates.iter().map(|(_, key)| *key).collect();
		let opened = read_answer(url, &keys)?;
		let slot = candidates[opened.candidate].0;
		let answer = opened.answer;
		let channel = match slot {
			Slot::Pending => self.pending.as_mut(),
			Slot::Current => self.current.as_mut(),
		}
		.ok_or(PairingError::NotPaired)?;
		if answer.account != channel.account {
			return Err(PairingError::AccountMismatch);
		}
		channel.received.check(answer.counter)?;
		let is_broken = matches!(
			self.status,
			PairingStatus::Broken(_) | PairingStatus::Outdated
		);
		match (slot, answer.message) {
			(
				Slot::Pending,
				AnswerMessage::Refused | AnswerMessage::Later { .. },
			) => Err(PairingError::UnexpectedAnswer),
			(
				Slot::Current,
				AnswerMessage::Paired(_)
				| AnswerMessage::Refused
				| AnswerMessage::Later { .. },
			) if is_broken => Err(PairingError::UnexpectedAnswer),
			(Slot::Pending, AnswerMessage::Paired(paired)) => {
				let replaced = self.adopt_pending(answer.counter)?;
				self.status = settled(paired.state);
				let origin = if replaced {
					PairedOrigin::Replacement
				} else {
					PairedOrigin::FirstPairing
				};
				Ok(Received::Paired { paired, origin })
			}
			(Slot::Pending, AnswerMessage::Broken(broken)) => {
				self.adopt_pending(answer.counter)?;
				self.status = PairingStatus::Broken(broken.clone());
				Ok(Received::Broken(broken))
			}
			(Slot::Current, AnswerMessage::Paired(paired)) => {
				channel.received.accept(answer.counter)?;
				self.status = settled(paired.state);
				Ok(Received::Paired {
					paired,
					origin: PairedOrigin::Renewal,
				})
			}
			(Slot::Current, AnswerMessage::Broken(broken)) => {
				channel.received.accept(answer.counter)?;
				self.pending = None;
				self.status = PairingStatus::Broken(broken.clone());
				Ok(Received::Broken(broken))
			}
			(Slot::Current, AnswerMessage::Refused) => {
				channel.received.accept(answer.counter)?;
				self.status =
					PairingStatus::PairAgain(PairAgainReason::Refused);
				Ok(Received::Refused)
			}
			(
				Slot::Current,
				AnswerMessage::Later {
					retry_after_seconds,
				},
			) => {
				channel.received.accept(answer.counter)?;
				if let PairingStatus::Renewing(renewal) = &mut self.status {
					*renewal = renewal.put_off(retry_after_seconds, now);
				}
				Ok(Received::Later)
			}
			(Slot::Pending, AnswerMessage::Unpaired) => {
				self.pending = None;
				self.unpaired(relay)
			}
			(Slot::Current, AnswerMessage::Unpaired) => self.unpaired(relay),
		}
	}

	pub fn foreground(
		&mut self,
		lookup: Lookup,
		now: i64,
	) -> Result<ForegroundStep, PairingError> {
		let Some(current) = self.current.as_mut() else {
			return Ok(ForegroundStep::Nothing);
		};
		let renewal = match (self.status.clone(), lookup) {
			(
				PairingStatus::Pairing
				| PairingStatus::Broken(_)
				| PairingStatus::Outdated
				| PairingStatus::Unpaired,
				_,
			) => {
				return Ok(ForegroundStep::Nothing);
			}
			(_, Lookup::Enrolled(state)) => {
				self.status = settled(state);
				return Ok(ForegroundStep::Nothing);
			}
			(PairingStatus::PairAgain(_), Lookup::Rejected) => {
				return Ok(ForegroundStep::Nothing);
			}
			(_, Lookup::Rejected) => {
				self.status =
					PairingStatus::PairAgain(PairAgainReason::Rejected);
				return Ok(ForegroundStep::ShowPairAgain);
			}
			(PairingStatus::PairAgain(_), Lookup::Gone) => {
				return Ok(ForegroundStep::Nothing);
			}
			(PairingStatus::Renewing(renewal), Lookup::Gone) => renewal,
			(
				PairingStatus::Ready | PairingStatus::Registering,
				Lookup::Gone,
			) => Renewal::UNTRIED,
		};
		if !renewal.due(now) {
			return Ok(ForegroundStep::Nothing);
		}
		if renewal.given_up(now) {
			self.status = PairingStatus::PairAgain(PairAgainReason::Unanswered);
			return Ok(ForegroundStep::ShowPairAgain);
		}
		let link =
			renew_link(&current.key, &mut current.sent, &current.account)?;
		self.status = PairingStatus::Renewing(renewal.tried(now));
		Ok(ForegroundStep::Open(link))
	}

	pub fn renewal_not_tried(&mut self, before: &HelperPairing) {
		self.status = before.status.clone();
	}

	pub fn renewal_declined(&mut self, before: &HelperPairing) {
		if let PairingStatus::Renewing(renewal) = &mut self.status {
			renewal.unanswered = before.unanswered();
		}
	}

	fn unanswered(&self) -> Option<Unanswered> {
		if let PairingStatus::Renewing(renewal) = &self.status {
			renewal.unanswered
		} else {
			None
		}
	}

	pub fn template(
		&mut self,
		template: &NotificationTemplate,
	) -> Result<SealedLink, PairingError> {
		let current = self.current.as_mut().ok_or(PairingError::NotPaired)?;
		Ok(template_link(
			&current.key,
			&mut current.sent,
			&current.account,
			template,
		)?)
	}

	pub fn cancel_pairing(&mut self) {
		self.pending = None;
		if self.current.is_none() {
			self.status = PairingStatus::Unpaired;
		}
	}

	pub fn stop(&mut self, broken: Broken) {
		self.pending = None;
		if self.current.is_some() {
			self.status = PairingStatus::Broken(broken);
		}
	}

	pub fn stop_outdated(&mut self) {
		self.pending = None;
		if self.current.is_some() {
			self.status = PairingStatus::Outdated;
		}
	}

	pub fn turn_off(mut self) -> Result<Option<SealedLink>, PairingError> {
		let Some(current) = self.current.as_mut() else {
			return Ok(None);
		};
		Ok(Some(forget_link(
			&current.key,
			&mut current.sent,
			slice::from_ref(&current.account),
		)?))
	}

	fn unpaired<S: Store>(
		&mut self,
		relay: &Ledger<S>,
	) -> Result<Received, PairingError> {
		self.current = None;
		self.status = if self.pending.is_some() {
			PairingStatus::Pairing
		} else {
			PairingStatus::Unpaired
		};
		Ok(Received::Unpaired {
			orphaned_tokens: relay.forget(None)?,
		})
	}

	fn adopt_pending(&mut self, counter: i64) -> Result<bool, PairingError> {
		let mut adopted = self.pending.take().ok_or(PairingError::NotPaired)?;
		adopted.received.accept(counter)?;
		Ok(self.current.replace(adopted).is_some())
	}
}

impl Channel {
	fn paired_with(
		server: HelperServer,
		template: Option<&NotificationTemplate>,
	) -> Result<(Channel, SealedLink), PairingError> {
		let account = AccountTag::generate()?;
		let (key, sent, link) = pair_link(&account, &server, template)?;
		let channel = Channel {
			key,
			account,
			server,
			sent,
			received: InboundCounter::new(),
		};
		Ok((channel, link))
	}
}

fn settled(state: EnrollmentState) -> PairingStatus {
	match state {
		EnrollmentState::Ready => PairingStatus::Ready,
		EnrollmentState::Registering => PairingStatus::Registering,
	}
}

mod renewal;
mod stored;
#[cfg(test)]
mod tests;

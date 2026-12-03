use crate::ledger::{
	Ledger, RelayBreak, RelayRecord, RelayTarget, Store, Unwritten,
};
use crate::registrar::RelayOutcome;
use crate::stop::{KillSwitch, Shutdown, Stop};

pub const CHECK_INTERVAL_SECONDS: i64 = 15 * 60;
pub const CHECK_SPACING_SECONDS: i64 = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Upkeep {
	Done,
	Retry,
	Gone,
	Adopt(String),
	Stop(Stop),
	Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckTrigger {
	AppOpened,
	Scheduled,
}

impl CheckTrigger {
	fn interval_seconds(self) -> i64 {
		match self {
			CheckTrigger::AppOpened => CHECK_INTERVAL_SECONDS,
			CheckTrigger::Scheduled => CHECK_SPACING_SECONDS,
		}
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckStart {
	Skip(Upkeep),
	Lookup(RelayTarget),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookupAnswer {
	Ready(Option<String>),
	Registering,
	Rejected,
	Gone,
	CredentialRejected,
	Refused,
	Unverified,
	Outdated,
	Paused,
	Retry { after_seconds: Option<i64> },
}

impl LookupAnswer {
	fn passed_the_check(&self) -> bool {
		match self {
			LookupAnswer::Ready(_)
			| LookupAnswer::Registering
			| LookupAnswer::Rejected
			| LookupAnswer::Gone
			| LookupAnswer::CredentialRejected
			| LookupAnswer::Refused => true,
			LookupAnswer::Unverified
			| LookupAnswer::Outdated
			| LookupAnswer::Paused
			| LookupAnswer::Retry { .. } => false,
		}
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnenrollAnswer {
	Done,
	Gone,
	CredentialRejected,
	Refused,
	Retry,
	Unverified,
	Outdated,
}

pub struct Maintenance<'a, S, D> {
	kill_switch: &'a KillSwitch<'a, S, D>,
}

impl<'a, S: Store, D: Shutdown> Maintenance<'a, S, D> {
	pub fn new(kill_switch: &'a KillSwitch<'a, S, D>) -> Maintenance<'a, S, D> {
		Maintenance { kill_switch }
	}

	pub fn start_check(&self, trigger: CheckTrigger) -> CheckStart {
		if !self.kill_switch.settled() {
			return CheckStart::Skip(Upkeep::Retry);
		}
		let ledger = self.ledger();
		if trigger == CheckTrigger::AppOpened && ledger.check_put_off() {
			return CheckStart::Skip(Upkeep::Done);
		}
		let Some(target) = ledger.target() else {
			return CheckStart::Skip(Upkeep::Done);
		};
		if !ledger.check_due(trigger.interval_seconds()) {
			return CheckStart::Skip(Upkeep::Done);
		}
		if ledger.check_put_off() {
			return CheckStart::Skip(Upkeep::Retry);
		}
		CheckStart::Lookup(target)
	}

	pub fn looked_up(
		&self,
		target: &RelayTarget,
		answer: LookupAnswer,
	) -> Upkeep {
		let ledger = self.ledger();
		if answer.passed_the_check() && ledger.resume().is_err() {
			return Upkeep::Retry;
		}
		let upkeep = match answer {
			LookupAnswer::Paused => self.paused(),
			LookupAnswer::Ready(Some(token)) => self.adopted(target, token),
			LookupAnswer::Ready(None) | LookupAnswer::Registering => {
				Upkeep::Done
			}
			LookupAnswer::Rejected => {
				self.broken(target, RelayBreak::RecordGone)
			}
			LookupAnswer::CredentialRejected => {
				self.broken(target, RelayBreak::CredentialRejected)
			}
			LookupAnswer::Gone => self.gone(target),
			LookupAnswer::Unverified => Upkeep::Stop(Stop::Unverified),
			LookupAnswer::Outdated => Upkeep::Stop(Stop::Outdated),
			LookupAnswer::Refused => self.put_off(None),
			LookupAnswer::Retry { after_seconds } => {
				self.put_off(after_seconds)
			}
		};
		match upkeep {
			Upkeep::Retry => Upkeep::Retry,
			Upkeep::Stop(stop) => {
				ledger.record_checked().ok();
				Upkeep::Stop(stop)
			}
			upkeep => match ledger.record_checked() {
				Ok(()) => upkeep,
				Err(Unwritten) => Upkeep::Retry,
			},
		}
	}

	pub fn unenrolls(&self) -> Unenrolls<'a, S> {
		Unenrolls::new(self.ledger())
	}

	fn ledger(&self) -> &'a Ledger<S> {
		self.kill_switch.ledger()
	}

	fn adopted(&self, target: &RelayTarget, token: String) -> Upkeep {
		let ledger = self.ledger();
		if ledger.fcm_token().as_deref() == Some(token.as_str())
			|| !ledger.serves(target)
		{
			return Upkeep::Done;
		}
		Upkeep::Adopt(token)
	}

	fn gone(&self, target: &RelayTarget) -> Upkeep {
		if self.ledger().enrollment().as_ref() == Some(&target.enrollment) {
			Upkeep::Gone
		} else {
			Upkeep::Done
		}
	}

	fn paused(&self) -> Upkeep {
		match self.ledger().pause() {
			Ok(()) => Upkeep::Paused,
			Err(Unwritten) => Upkeep::Retry,
		}
	}

	fn broken(&self, target: &RelayTarget, reason: RelayBreak) -> Upkeep {
		match self.ledger().break_served(target, reason) {
			Ok(()) => Upkeep::Done,
			Err(Unwritten) => Upkeep::Retry,
		}
	}

	fn put_off(&self, after_seconds: Option<i64>) -> Upkeep {
		self.ledger()
			.put_off_check(
				after_seconds.unwrap_or(0).max(CHECK_SPACING_SECONDS),
			)
			.ok();
		Upkeep::Retry
	}
}

pub struct Unenrolls<'a, S> {
	ledger: &'a Ledger<S>,
	queued: Vec<RelayRecord>,
	position: usize,
	retry: bool,
}

impl<'a, S: Store> Unenrolls<'a, S> {
	fn new(ledger: &'a Ledger<S>) -> Unenrolls<'a, S> {
		Unenrolls {
			ledger,
			queued: ledger.orphaned_records().into_iter().collect(),
			position: 0,
			retry: false,
		}
	}

	pub fn next_record(&mut self) -> Option<RelayRecord> {
		while let Some(record) = self.queued.get(self.position).cloned() {
			self.position += 1;
			if !self.ledger.orphaned_records().contains(&record) {
				continue;
			}
			return Some(record);
		}
		None
	}

	pub fn answered(&mut self, record: &RelayRecord, answer: UnenrollAnswer) {
		match answer {
			UnenrollAnswer::Retry => self.retry = true,
			UnenrollAnswer::Unverified | UnenrollAnswer::Outdated => {}
			UnenrollAnswer::Done
			| UnenrollAnswer::Gone
			| UnenrollAnswer::CredentialRejected
			| UnenrollAnswer::Refused => {
				if self.ledger.record_unenrolled(record).is_err() {
					self.retry = true;
				}
			}
		}
	}

	pub fn outcome(&self) -> RelayOutcome {
		if self.retry {
			RelayOutcome::Failed
		} else {
			RelayOutcome::Done
		}
	}
}

#[cfg(test)]
mod tests;

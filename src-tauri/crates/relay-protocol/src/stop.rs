use crate::ledger::{Ledger, Store};
use crate::registrar::Settling;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stop {
	Unverified,
	Outdated,
}

impl Stop {
	const ALL: [Stop; 2] = [Stop::Unverified, Stop::Outdated];

	pub fn wire(self) -> &'static str {
		match self {
			Stop::Unverified => "unverified",
			Stop::Outdated => "outdated",
		}
	}

	pub fn of_wire(wire: &str) -> Option<Stop> {
		Stop::ALL.into_iter().find(|stop| stop.wire() == wire)
	}

	pub fn prompts_update(self) -> bool {
		match self {
			Stop::Outdated => true,
			Stop::Unverified => false,
		}
	}

	pub(crate) fn stored(wire: &str) -> Stop {
		Stop::of_wire(wire).unwrap_or(Stop::Unverified)
	}
}

pub const STOP_RETRY_SECONDS: i64 = 15 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopRetry<F> {
	pub due_seconds: i64,
	pub failure: F,
}

pub trait Shutdown {
	type Failure;

	fn abort_setup(&self) -> Result<(), Self::Failure>;

	fn cancel_jobs(&self) -> Result<(), Self::Failure>;

	fn unregister_distributor(
		&self,
		instance: &str,
	) -> Result<(), Self::Failure>;

	fn schedule_orphan_cleanup(&self) -> Result<(), Self::Failure>;

	fn leave_relay(&self) -> Result<(), Self::Failure>;

	fn delete_orphans_promptly(&self) -> Result<(), Self::Failure>;

	fn schedule_stop_retry(&self, retry: StopRetry<Self::Failure>);
}

pub struct KillSwitch<'a, S, D> {
	ledger: &'a Ledger<S>,
	shutdown: &'a D,
}

impl<'a, S: Store, D: Shutdown> KillSwitch<'a, S, D> {
	pub fn new(ledger: &'a Ledger<S>, shutdown: &'a D) -> KillSwitch<'a, S, D> {
		KillSwitch { ledger, shutdown }
	}

	pub fn ledger(&self) -> &'a Ledger<S> {
		self.ledger
	}

	pub fn fire_on(&self, stop: Stop) -> bool {
		if self.ledger.instance().is_none() {
			return true;
		}
		self.ledger.begin_stop(stop);
		self.settled();
		true
	}

	pub fn unfinished(&self) -> bool {
		self.ledger.stopping()
	}

	pub fn settled(&self) -> bool {
		match self.finish_stop() {
			Ok(()) => self.ledger.clear_stop_retry(),
			Err(failure) => {
				let due_seconds =
					self.ledger.now().saturating_add(STOP_RETRY_SECONDS);
				self.ledger.replace_stop_retry(due_seconds);
				self.shutdown.schedule_stop_retry(StopRetry {
					due_seconds,
					failure,
				});
			}
		}
		!self.unfinished()
	}

	fn finish_stop(&self) -> Result<(), D::Failure> {
		let Some(stop) = self.ledger.unfinished_stop() else {
			return Ok(());
		};
		self.stop(stop)?;
		self.ledger.end_stop();
		Ok(())
	}

	fn stop(&self, stop: Stop) -> Result<(), D::Failure> {
		if let Some(instance) = self.ledger.instance() {
			self.shutdown.unregister_distributor(&instance)?;
			self.ledger.forget(Some(stop));
		}
		self.shutdown.cancel_jobs()?;
		if self.ledger.orphans_pending() {
			self.shutdown.schedule_orphan_cleanup()?;
		}
		self.shutdown.leave_relay()?;
		if self.ledger.orphans().is_some() {
			self.shutdown.delete_orphans_promptly()?;
		}
		Ok(())
	}
}

impl<S: Store, D: Shutdown> Settling for KillSwitch<'_, S, D> {
	fn settled(&self) -> bool {
		KillSwitch::settled(self)
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServerCall {
	Keys,
	Check,
	Enroll,
	Confirm,
	Lookup,
	Update,
	Unenroll,
}

impl ServerCall {
	pub const ALL: [ServerCall; 7] = [
		ServerCall::Keys,
		ServerCall::Check,
		ServerCall::Enroll,
		ServerCall::Confirm,
		ServerCall::Lookup,
		ServerCall::Update,
		ServerCall::Unenroll,
	];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
	Open(ServerCall),
	Refused(ServerCall),
}

pub struct StopGate<'a, S, D> {
	kill_switch: &'a KillSwitch<'a, S, D>,
}

impl<'a, S: Store, D: Shutdown> StopGate<'a, S, D> {
	pub fn new(kill_switch: &'a KillSwitch<'a, S, D>) -> StopGate<'a, S, D> {
		StopGate { kill_switch }
	}

	pub fn admit(&self, call: ServerCall) -> Admission {
		if !self.kill_switch.unfinished() {
			return Admission::Open(call);
		}
		self.kill_switch.settled();
		Admission::Refused(call)
	}
}

#[cfg(test)]
mod tests;

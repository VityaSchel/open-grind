use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::ledger::{Ledger, Store, Unwritten};
use crate::registrar::Settling;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stop {
	Unverified,
	Outdated,
	Damaged,
}

impl Stop {
	const ALL: [Stop; 3] = [Stop::Unverified, Stop::Outdated, Stop::Damaged];

	pub fn wire(self) -> &'static str {
		match self {
			Stop::Unverified => "unverified",
			Stop::Outdated => "outdated",
			Stop::Damaged => "damaged",
		}
	}

	pub fn of_wire(wire: &str) -> Option<Stop> {
		Stop::ALL.into_iter().find(|stop| stop.wire() == wire)
	}

	pub fn prompts_update(self) -> bool {
		match self {
			Stop::Outdated => true,
			Stop::Unverified | Stop::Damaged => false,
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
	pub stop: Option<Stop>,
	pub failure: F,
}

pub trait Shutdown {
	type Failure: From<Unwritten>;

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

pub(crate) struct PendingStop {
	stop: Mutex<Option<Stop>>,
}

impl PendingStop {
	pub(crate) const fn none() -> PendingStop {
		PendingStop {
			stop: Mutex::new(None),
		}
	}

	fn stop(&self) -> MutexGuard<'_, Option<Stop>> {
		self.stop.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn recorded(&self, stop: Stop) {
		let mut pending = self.stop();
		if *pending == Some(stop) {
			*pending = None;
		}
	}
}

static PENDING_STOP: PendingStop = PendingStop::none();

pub struct KillSwitch<'a, S, D> {
	ledger: &'a Ledger<S>,
	shutdown: &'a D,
	pending: &'a PendingStop,
}

impl<'a, S: Store, D: Shutdown> KillSwitch<'a, S, D> {
	pub fn new(ledger: &'a Ledger<S>, shutdown: &'a D) -> KillSwitch<'a, S, D> {
		KillSwitch {
			ledger,
			shutdown,
			pending: &PENDING_STOP,
		}
	}

	#[cfg(test)]
	pub(crate) fn in_process(
		ledger: &'a Ledger<S>,
		shutdown: &'a D,
		pending: &'a PendingStop,
	) -> KillSwitch<'a, S, D> {
		KillSwitch {
			ledger,
			shutdown,
			pending,
		}
	}

	#[cfg(any(test, feature = "test-support"))]
	pub fn isolated(
		ledger: &'a Ledger<S>,
		shutdown: &'a D,
	) -> KillSwitch<'a, S, D> {
		KillSwitch {
			ledger,
			shutdown,
			pending: Box::leak(Box::new(PendingStop::none())),
		}
	}

	pub fn ledger(&self) -> &'a Ledger<S> {
		self.ledger
	}

	pub fn fire_on(&self, stop: Stop) -> bool {
		if self.ledger.instance().is_none() {
			return true;
		}
		match self.ledger.begin_stop(stop) {
			Ok(()) => {
				self.settled();
			}
			Err(unwritten) => self.stop_unrecorded(stop, unwritten),
		}
		true
	}

	pub fn unfinished(&self) -> bool {
		self.ledger.stopping() || self.pending.stop().is_some()
	}

	pub fn retried(&self, stop: Option<Stop>) -> bool {
		match stop {
			Some(stop) if self.ledger.instance().is_some() => {
				self.fire_on(stop);
				!self.unfinished()
			}
			Some(_) | None => self.settled(),
		}
	}

	pub fn settled(&self) -> bool {
		let finished = self
			.ledger
			.repair()
			.map_err(D::Failure::from)
			.and_then(|()| self.record_pending())
			.and_then(|()| self.finish_stop());
		match finished {
			Ok(()) => {
				if let Err(unwritten) = self.ledger.clear_stop_retry() {
					self.retry_later(None, unwritten.into());
				}
			}
			Err(failure) => self.retry_later(None, failure),
		}
		!self.unfinished()
	}

	fn retry_later(&self, stop: Option<Stop>, failure: D::Failure) {
		let due_seconds = self.ledger.now().saturating_add(STOP_RETRY_SECONDS);
		let failure = match self.ledger.replace_stop_retry(due_seconds) {
			Ok(()) => failure,
			Err(unwritten) => unwritten.into(),
		};
		self.shutdown.schedule_stop_retry(StopRetry {
			due_seconds,
			stop,
			failure,
		});
	}

	fn record_pending(&self) -> Result<(), D::Failure> {
		let Some(stop) = *self.pending.stop() else {
			return Ok(());
		};
		self.ledger.begin_stop(stop)?;
		self.pending.recorded(stop);
		Ok(())
	}

	fn stop_unrecorded(&self, stop: Stop, unwritten: Unwritten) {
		self.pending.stop().replace(stop);
		let stopped = self.stop(stop);
		self.retry_later(
			Some(stop),
			stopped.err().unwrap_or_else(|| unwritten.into()),
		);
	}

	fn finish_stop(&self) -> Result<(), D::Failure> {
		let Some(stop) = self.ledger.unfinished_stop() else {
			return Ok(());
		};
		match stop {
			Stop::Damaged => self.shutdown.abort_setup()?,
			Stop::Unverified | Stop::Outdated => {}
		}
		self.stop(stop)?;
		self.ledger.end_stop()?;
		Ok(())
	}

	fn stop(&self, stop: Stop) -> Result<(), D::Failure> {
		if let Some(instance) = self.ledger.instance() {
			self.shutdown.unregister_distributor(&instance)?;
			self.ledger.forget(Some(stop))?;
			if self.ledger.instance().is_some() {
				return Err(Unwritten.into());
			}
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

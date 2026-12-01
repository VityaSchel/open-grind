use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use zeroize::Zeroize;

use crate::voice::capture::{CaptureFailure, Lease, OpenError, PcmSink};

const WANTED_POLL: Duration = Duration::from_millis(50);

pub struct Feed {
	listening: AtomicBool,
	outlet: Mutex<Option<PcmSink>>,
	alarm: Mutex<Option<PcmSink>>,
	stage: Mutex<Stage>,
	changed: Condvar,
}

#[derive(Default)]
struct Stage {
	owned: bool,
	heard: bool,
	stopping: bool,
	refusal: Option<OpenError>,
}

impl Stage {
	fn is_settled(&self) -> bool {
		self.heard || self.stopping || self.refusal.is_some()
	}
}

pub struct Ownership {
	feed: Arc<Feed>,
	lease: Option<Lease>,
}

impl Drop for Ownership {
	fn drop(&mut self) {
		drop(self.lease.take());
		self.feed.advance(|stage| stage.owned = false);
	}
}

impl Feed {
	pub fn new(sink: PcmSink) -> Arc<Self> {
		Arc::new(Self {
			listening: AtomicBool::new(true),
			outlet: Mutex::new(Some(sink.clone())),
			alarm: Mutex::new(Some(sink)),
			stage: Mutex::default(),
			changed: Condvar::new(),
		})
	}

	pub fn accept<'pcm>(
		&self,
		samples: impl FnOnce() -> &'pcm mut [i16],
	) -> bool {
		let outlet = lock(&self.outlet);
		let pcm = samples();
		let empty = pcm.is_empty();
		let wanted = match outlet.as_ref() {
			Some(sink) if self.is_listening() && empty => sink.wanted(),
			Some(sink) if self.is_listening() => sink.hand_over(pcm),
			Some(_) | None => false,
		};
		pcm.zeroize();
		drop(outlet);
		match (wanted, empty) {
			(true, true) => {}
			(true, false) => self.advance(|stage| stage.heard = true),
			(false, _) => self.stop(),
		}
		wanted
	}

	pub fn without_callbacks(&self, run: impl FnOnce()) {
		let outlet = lock(&self.outlet);
		run();
		drop(outlet);
	}

	pub fn fail(&self, failure: CaptureFailure) {
		self.ignore();
		let alarm = lock(&self.alarm).take();
		if let Some(sink) = alarm {
			let refusal = refusal_after(&failure);
			sink.fail(failure);
			self.refuse(refusal);
		}
		self.stop();
	}

	pub fn refuse(&self, refusal: OpenError) {
		self.ignore();
		self.advance(|stage| {
			stage.refusal.get_or_insert(refusal);
			stage.stopping = true;
		});
	}

	pub fn ignore(&self) {
		self.listening.store(false, Ordering::SeqCst);
	}

	pub fn stop(&self) {
		self.ignore();
		self.advance(|stage| stage.stopping = true);
	}

	pub fn close(&self) {
		self.ignore();
		drop(lock(&self.alarm).take());
		drop(lock(&self.outlet).take());
		self.stop();
	}

	fn is_listening(&self) -> bool {
		self.listening.load(Ordering::SeqCst)
	}

	pub fn wanted(&self) -> bool {
		self.is_listening()
			&& lock(&self.outlet).as_ref().is_some_and(PcmSink::wanted)
	}

	pub fn still_wanted(&self) -> Result<(), OpenError> {
		if self.wanted() {
			Ok(())
		} else {
			Err(ended_early())
		}
	}

	pub fn is_live(&self) -> bool {
		self.is_listening() && lock(&self.stage).heard
	}

	pub fn own(self: &Arc<Self>) -> Option<Ownership> {
		if !self.wanted() {
			self.stop();
			return None;
		}
		let lease = lock(&self.outlet).as_ref()?.lease();
		let mut stage = lock(&self.stage);
		if stage.stopping {
			return None;
		}
		stage.owned = true;
		Some(Ownership {
			feed: Arc::clone(self),
			lease: Some(lease),
		})
	}

	pub fn until_heard(&self, deadline: Instant) -> Result<(), OpenError> {
		loop {
			let poll = deadline.min(Instant::now() + WANTED_POLL);
			let stage = self.wait(Some(poll), Stage::is_settled);
			if stage.is_settled() || poll == deadline {
				return match &stage.refusal {
					Some(refusal) => Err(refusal.clone()),
					None if stage.stopping => Err(ended_early()),
					None if stage.heard => Ok(()),
					None => Err(OpenError::Failed(
						"no audio arrived in time".into(),
					)),
				};
			}
			drop(stage);
			self.still_wanted()?;
		}
	}

	pub fn until_stopped(&self) {
		drop(self.wait(None, |stage| stage.stopping));
	}

	pub fn until_released(&self, patience: Duration) -> bool {
		let deadline = Instant::now() + patience;
		!self.wait(Some(deadline), |stage| !stage.owned).owned
	}

	fn advance(&self, change: impl FnOnce(&mut Stage)) {
		change(&mut lock(&self.stage));
		self.changed.notify_all();
	}

	fn wait(
		&self,
		deadline: Option<Instant>,
		settled: impl Fn(&Stage) -> bool,
	) -> MutexGuard<'_, Stage> {
		let mut stage = lock(&self.stage);
		while !settled(&stage) {
			let Some(deadline) = deadline else {
				stage = self
					.changed
					.wait(stage)
					.unwrap_or_else(PoisonError::into_inner);
				continue;
			};
			let left = deadline.saturating_duration_since(Instant::now());
			if left.is_zero() {
				break;
			}
			(stage, _) = self
				.changed
				.wait_timeout(stage, left)
				.unwrap_or_else(PoisonError::into_inner);
		}
		stage
	}
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
	mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn ended_early() -> OpenError {
	OpenError::Failed("the capture ended before it began".into())
}

pub fn refusal_after(failure: &CaptureFailure) -> OpenError {
	match failure {
		CaptureFailure::DeviceLost => OpenError::NoMicrophone,
		CaptureFailure::Interrupted => OpenError::Busy,
		CaptureFailure::Silenced => OpenError::Muted,
		CaptureFailure::Hidden => OpenError::Hidden,
		CaptureFailure::Failed(reason) => OpenError::Failed(reason.clone()),
	}
}

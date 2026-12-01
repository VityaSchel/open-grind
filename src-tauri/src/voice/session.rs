use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use tokio::runtime::Handle;
use tokio::sync::{watch, Notify};
use tokio::task::JoinHandle;
use zeroize::Zeroizing;

use super::capture::{
	CaptureFailure, OpenMicrophone, PcmReceiver, SAMPLE_RATE,
};
use super::encoding::Encoder;
use super::loudness::Loudness;
use super::{EndReason, Events};

pub(super) const MAX_SAMPLES: usize = 65 * SAMPLE_RATE as usize;
const SAMPLES_PER_MS: usize = SAMPLE_RATE as usize / 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ending {
	Canceled,
	Stopped(EndReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
	Opening,
	Ready,
	Live,
	Full,
	Finishing,
	Finished,
	Ended(Ending),
}

impl Stage {
	const BEFORE_THE_END: [Stage; 6] = [
		Stage::Opening,
		Stage::Ready,
		Stage::Live,
		Stage::Full,
		Stage::Finishing,
		Stage::Finished,
	];
	const CANCELED: u8 = Self::BEFORE_THE_END.len() as u8;
	const STOPPED: u8 = Self::CANCELED + 1;

	const fn code(self) -> u8 {
		match self {
			Stage::Opening => 0,
			Stage::Ready => 1,
			Stage::Live => 2,
			Stage::Full => 3,
			Stage::Finishing => 4,
			Stage::Finished => 5,
			Stage::Ended(Ending::Canceled) => Self::CANCELED,
			Stage::Ended(Ending::Stopped(reason)) => {
				Self::STOPPED + reason as u8
			}
		}
	}

	fn of(code: u8) -> Self {
		if let Some(stage) = Self::BEFORE_THE_END.get(usize::from(code)) {
			return *stage;
		}
		let stopped = code
			.checked_sub(Self::STOPPED)
			.and_then(|reason| EndReason::ALL.get(usize::from(reason)));
		Stage::Ended(match stopped {
			Some(reason) => Ending::Stopped(*reason),
			None => Ending::Canceled,
		})
	}

	pub(super) fn is_over(self) -> bool {
		matches!(self, Stage::Finished | Stage::Ended(_))
	}

	pub(super) fn is_capturing(self) -> bool {
		matches!(self, Stage::Opening | Stage::Ready | Stage::Live)
	}

	pub(super) fn is_recording(self) -> bool {
		self.is_capturing() || self == Stage::Full
	}
}

struct Take {
	encoder: Option<Box<dyn Encoder>>,
	first_buffer_dropped: bool,
	samples: usize,
}

impl Take {
	fn keep(&mut self, pcm: &[i16]) -> bool {
		let Some(encoder) = self.encoder.as_mut() else {
			return false;
		};
		if !self.first_buffer_dropped {
			self.first_buffer_dropped = !pcm.is_empty();
			return true;
		}
		let room = MAX_SAMPLES.saturating_sub(self.samples);
		let kept = &pcm[..pcm.len().min(room)];
		encoder.push(kept);
		self.samples += kept.len();
		self.samples < MAX_SAMPLES
	}

	fn finish(&mut self) -> Option<Sealed> {
		let encoder = self.encoder.take()?;
		let samples = self.samples;
		let bytes = encoder.finish();
		let duration_ms = (samples / SAMPLES_PER_MS) as u64;
		Some(Sealed { duration_ms, bytes })
	}
}

pub(super) struct Sealed {
	pub duration_ms: u64,
	pub bytes: Zeroizing<Vec<u8>>,
}

enum Slot {
	Waiting,
	Open(Box<dyn OpenMicrophone>),
	Closed,
}

pub(super) struct SessionParts {
	pub attempt: String,
	pub profile_id: String,
	pub sessions: watch::Receiver<Option<grindr::Session>>,
	pub encoder: Box<dyn Encoder>,
	pub runtime: Handle,
}

pub(super) struct Session {
	attempt: String,
	profile_id: String,
	sessions: watch::Receiver<Option<grindr::Session>>,
	stage: AtomicU8,
	take: Mutex<Take>,
	slot: Mutex<Slot>,
	repeated_events: Mutex<Vec<Events>>,
	heard: AtomicU64,
	loudness: Loudness,
	answers: AtomicU64,
	woken: Notify,
	runtime: Handle,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
	mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Session {
	pub(super) fn new(parts: SessionParts) -> Self {
		Self {
			attempt: parts.attempt,
			profile_id: parts.profile_id,
			sessions: parts.sessions,
			stage: AtomicU8::new(Stage::Opening.code()),
			take: Mutex::new(Take {
				encoder: Some(parts.encoder),
				first_buffer_dropped: false,
				samples: 0,
			}),
			slot: Mutex::new(Slot::Waiting),
			repeated_events: Mutex::default(),
			heard: AtomicU64::new(0),
			loudness: Loudness::new(),
			answers: AtomicU64::new(0),
			woken: Notify::new(),
			runtime: parts.runtime,
		}
	}

	pub(super) fn attempt(&self) -> &str {
		&self.attempt
	}

	pub(super) fn profile_id(&self) -> &str {
		&self.profile_id
	}

	pub(super) fn sessions(&self) -> watch::Receiver<Option<grindr::Session>> {
		self.sessions.clone()
	}

	pub(super) fn stage(&self) -> Stage {
		Stage::of(self.stage.load(Ordering::SeqCst))
	}

	pub(super) fn buffers_heard(&self) -> u64 {
		self.heard.load(Ordering::SeqCst)
	}

	pub(super) fn take_loudness(&self) -> Option<u16> {
		self.loudness.take()
	}

	pub(super) fn page_answers(&self) -> u64 {
		self.answers.load(Ordering::SeqCst)
	}

	pub(super) fn page_answered(&self) {
		self.answers.fetch_add(1, Ordering::SeqCst);
	}

	pub(super) async fn woken(&self) {
		self.woken.notified().await;
	}

	pub(super) async fn over(&self) -> Stage {
		loop {
			let stage = self.stage();
			if stage.is_over() {
				return stage;
			}
			self.woken().await;
		}
	}

	fn advance(&self, from: Stage, to: Stage) -> bool {
		self.stage
			.compare_exchange(
				from.code(),
				to.code(),
				Ordering::SeqCst,
				Ordering::SeqCst,
			)
			.is_ok()
	}

	pub(super) fn ready(&self) -> bool {
		self.advance(Stage::Opening, Stage::Ready)
	}

	pub(super) fn begin(&self) -> bool {
		if self.advance(Stage::Ready, Stage::Live) {
			self.page_answered();
			return true;
		}
		matches!(self.stage(), Stage::Live | Stage::Full)
	}

	pub(super) fn stop(&self) -> bool {
		self.advance(Stage::Live, Stage::Finishing)
			|| self.advance(Stage::Full, Stage::Finishing)
	}

	pub(super) fn flush(&self) -> Option<Sealed> {
		let flushed = catch_unwind(AssertUnwindSafe(|| {
			let mut take = locked(&self.take);
			match self.stage() {
				Stage::Finishing => take.finish(),
				_ => None,
			}
		}));
		flushed.unwrap_or_else(|_| {
			self.end(Ending::Stopped(EndReason::Failed));
			None
		})
	}

	pub(super) fn finished(&self) -> bool {
		let finished = self.advance(Stage::Finishing, Stage::Finished);
		if finished {
			self.woken.notify_one();
		}
		finished
	}

	pub(super) fn end(&self, ending: Ending) -> bool {
		self.end_if(ending, |stage| !stage.is_over())
	}

	pub(super) fn end_capture(&self, reason: EndReason) -> bool {
		self.end_if(Ending::Stopped(reason), Stage::is_capturing)
	}

	pub(super) fn hide(&self) -> bool {
		self.end_if(Ending::Stopped(EndReason::Hidden), Stage::is_recording)
	}

	fn end_if(&self, ending: Ending, applies: impl Fn(Stage) -> bool) -> bool {
		let ended = self
			.stage
			.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |code| {
				applies(Stage::of(code)).then_some(Stage::Ended(ending).code())
			})
			.is_ok();
		if ended {
			self.wipe();
			self.release();
			self.woken.notify_one();
		}
		ended
	}

	fn wipe(&self) {
		let mut take = locked(&self.take);
		take.encoder = None;
		take.samples = 0;
	}

	pub(super) fn keep_alive(&self, events: Events) {
		locked(&self.repeated_events).push(events);
	}

	pub(super) fn attach(&self, microphone: Box<dyn OpenMicrophone>) {
		let refused = {
			let mut slot = locked(&self.slot);
			match *slot {
				Slot::Waiting => {
					*slot = Slot::Open(microphone);
					None
				}
				Slot::Open(_) | Slot::Closed => Some(microphone),
			}
		};
		if let Some(microphone) = refused {
			microphone.close();
		}
	}

	pub(super) fn release(&self) -> Option<JoinHandle<()>> {
		let slot = std::mem::replace(&mut *locked(&self.slot), Slot::Closed);
		let Slot::Open(microphone) = slot else {
			return None;
		};
		Some(self.runtime.spawn_blocking(move || microphone.close()))
	}

	fn keep(&self, pcm: &[i16]) -> bool {
		let kept = catch_unwind(AssertUnwindSafe(|| {
			let mut take = locked(&self.take);
			self.stage() == Stage::Live && {
				let samples = take.samples;
				let room_left = take.keep(pcm);
				self.loudness.hear(&pcm[..take.samples - samples]);
				if !room_left && self.advance(Stage::Live, Stage::Full) {
					self.woken.notify_one();
				}
				room_left
			}
		}));
		kept.unwrap_or_else(|_| {
			self.end(Ending::Stopped(EndReason::Failed));
			false
		})
	}
}

impl PcmReceiver for Session {
	fn wanted(&self) -> bool {
		self.stage().is_capturing()
	}

	fn receive(&self, pcm: &[i16]) -> bool {
		match self.stage() {
			Stage::Opening | Stage::Ready => {
				self.heard.fetch_add(1, Ordering::SeqCst);
				true
			}
			Stage::Live => {
				self.heard.fetch_add(1, Ordering::SeqCst);
				self.keep(pcm)
			}
			Stage::Full
			| Stage::Finishing
			| Stage::Finished
			| Stage::Ended(_) => false,
		}
	}

	fn fail(&self, failure: CaptureFailure) {
		if let CaptureFailure::Failed(detail) = &failure {
			tracing::warn!("[voice] the microphone failed: {detail}");
		}
		self.end_capture(failure.into());
	}
}

impl From<CaptureFailure> for EndReason {
	fn from(failure: CaptureFailure) -> Self {
		match failure {
			CaptureFailure::DeviceLost => EndReason::DeviceLost,
			CaptureFailure::Interrupted => EndReason::Interrupted,
			CaptureFailure::Silenced => EndReason::Silenced,
			CaptureFailure::Hidden => EndReason::Hidden,
			CaptureFailure::Failed(_) => EndReason::Failed,
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_stage_survives_being_stored_as_a_number() {
		let ended = EndReason::ALL
			.into_iter()
			.map(Ending::Stopped)
			.chain([Ending::Canceled])
			.map(Stage::Ended);
		for stage in Stage::BEFORE_THE_END.into_iter().chain(ended) {
			assert_eq!(Stage::of(stage.code()), stage);
		}
	}

	#[test]
	fn the_longest_recording_is_the_longest_the_server_accepts() {
		assert_eq!(MAX_SAMPLES / SAMPLES_PER_MS, 65_000);
	}

	#[test]
	fn an_unknown_stage_is_an_ended_one() {
		assert!(Stage::of(u8::MAX).is_over());
	}
}

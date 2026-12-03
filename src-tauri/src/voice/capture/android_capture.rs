#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use zeroize::Zeroize;

use super::{Access, CaptureFailure, Lease, OpenError, PcmSink};

const LOOK_AGAIN: Duration = Duration::from_millis(50);

pub fn access_of(state: &str) -> Result<Access, OpenError> {
	match state {
		"granted" => Ok(Access::Granted),
		"justGranted" => Ok(Access::JustGranted),
		"declined" => Ok(Access::Declined),
		"blocked" => Ok(Access::Blocked),
		"noMicrophone" => Err(OpenError::NoMicrophone),
		"muted" => Err(OpenError::Muted),
		"hidden" => Err(OpenError::Hidden),
		_ => Err(failed("unknown microphone state")),
	}
}

fn failed(detail: &str) -> OpenError {
	OpenError::Failed(detail.to_owned())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureEnd {
	NoMicrophone,
	Blocked,
	Muted,
	Busy,
	Silenced,
	Hidden,
	DeviceLost,
	Interrupted,
	Failed,
}

impl CaptureEnd {
	pub fn from_code(code: i32) -> Self {
		match code {
			1 => Self::NoMicrophone,
			2 => Self::Blocked,
			3 => Self::Muted,
			4 => Self::Busy,
			5 => Self::Silenced,
			6 => Self::Hidden,
			7 => Self::DeviceLost,
			8 => Self::Interrupted,
			_ => Self::Failed,
		}
	}

	fn refusal(self) -> OpenError {
		match self {
			Self::NoMicrophone | Self::DeviceLost => OpenError::NoMicrophone,
			Self::Blocked => OpenError::Blocked,
			Self::Muted => OpenError::Muted,
			Self::Busy | Self::Silenced | Self::Interrupted => OpenError::Busy,
			Self::Hidden => OpenError::Hidden,
			Self::Failed => failed("AudioRecord failed"),
		}
	}

	fn failure(self) -> CaptureFailure {
		match self {
			Self::NoMicrophone | Self::DeviceLost => CaptureFailure::DeviceLost,
			Self::Muted | Self::Silenced => CaptureFailure::Silenced,
			Self::Busy | Self::Interrupted => CaptureFailure::Interrupted,
			Self::Hidden => CaptureFailure::Hidden,
			Self::Blocked => {
				CaptureFailure::Failed("permission revoked".to_owned())
			}
			Self::Failed => {
				CaptureFailure::Failed("AudioRecord failed".to_owned())
			}
		}
	}
}

struct Wiped<'a>(&'a mut [u8]);

impl Drop for Wiped<'_> {
	fn drop(&mut self) {
		self.0.zeroize();
	}
}

fn samples(buffer: &mut [u8], bytes: i32) -> Option<&mut [i16]> {
	let bytes = usize::try_from(bytes).ok()?;
	let filled = buffer.get_mut(..bytes)?;
	let (before, samples, after) = unsafe { filled.align_to_mut::<i16>() };
	(before.is_empty() && after.is_empty()).then_some(samples)
}

type Opened = Result<(), OpenError>;

#[derive(Default)]
struct Progress {
	start: Option<Opened>,
	released: bool,
}

pub struct Capture {
	id: i64,
	sink: PcmSink,
	wanted: AtomicBool,
	handing_over: Mutex<()>,
	capture_thread: OnceLock<ThreadId>,
	progress: Mutex<Progress>,
	progressed: Condvar,
}

impl Capture {
	fn new(id: i64, sink: PcmSink) -> Self {
		Self {
			id,
			sink,
			wanted: AtomicBool::new(true),
			handing_over: Mutex::new(()),
			capture_thread: OnceLock::new(),
			progress: Mutex::new(Progress::default()),
			progressed: Condvar::new(),
		}
	}

	pub fn id(&self) -> i64 {
		self.id
	}

	pub fn wait_for_audio(&self, patience: Duration) -> Opened {
		let deadline = Instant::now() + patience;
		loop {
			let left = deadline.saturating_duration_since(Instant::now());
			let start = self.start_within(left.min(LOOK_AGAIN));
			if let Some(start) = start {
				return start;
			}
			if left.is_zero() {
				self.wanted.store(false, Ordering::SeqCst);
				return Err(failed("no audio arrived in time"));
			}
			self.is_wanted();
		}
	}

	fn start_within(&self, patience: Duration) -> Option<Opened> {
		let (progress, _) = self
			.progressed
			.wait_timeout_while(self.progress(), patience, |progress| {
				progress.start.is_none()
			})
			.unwrap_or_else(PoisonError::into_inner);
		progress.start.clone()
	}

	fn stop(&self) {
		self.wanted.store(false, Ordering::SeqCst);
		if !self.is_capture_thread() {
			drop(self.take_turn());
		}
	}

	fn close(&self, patience: Duration) -> bool {
		self.stop();
		if self.is_capture_thread() {
			return false;
		}
		if self.capture_thread.get().is_none() {
			return true;
		}
		let (progress, _) = self
			.progressed
			.wait_timeout_while(self.progress(), patience, |progress| {
				!progress.released
			})
			.unwrap_or_else(PoisonError::into_inner);
		progress.released
	}

	fn deliver(&self, buffer: &mut [u8], bytes: i32) -> bool {
		let turn = self.take_turn();
		let _ = self.capture_thread.set(thread::current().id());
		if bytes == 0 || !self.is_wanted() {
			return self.is_wanted();
		}
		let Some(pcm) = samples(buffer, bytes) else {
			drop(turn);
			self.end(CaptureEnd::Failed);
			return false;
		};
		if !self.sink.hand_over(pcm) {
			self.wanted.store(false, Ordering::SeqCst);
		}
		self.settle_start(Ok(()));
		self.is_wanted()
	}

	fn end(&self, end: CaptureEnd) {
		if !self.is_wanted() || !self.wanted.swap(false, Ordering::SeqCst) {
			return;
		}
		if !self.settle_start(Err(end.refusal())) {
			self.sink.fail(end.failure());
		}
	}

	fn released(&self) {
		self.end(CaptureEnd::Failed);
		self.progress().released = true;
		self.progressed.notify_all();
	}

	fn is_wanted(&self) -> bool {
		if !self.sink.wanted() {
			self.wanted.store(false, Ordering::SeqCst);
			self.settle_start(Err(failed("nobody wants the audio any more")));
		}
		self.wanted.load(Ordering::SeqCst)
	}

	fn is_capture_thread(&self) -> bool {
		self.capture_thread.get() == Some(&thread::current().id())
	}

	fn settle_start(&self, start: Opened) -> bool {
		let mut progress = self.progress();
		let is_undecided = progress.start.is_none();
		if is_undecided {
			progress.start = Some(start);
			self.progressed.notify_all();
		}
		is_undecided
	}

	fn take_turn(&self) -> MutexGuard<'_, ()> {
		self.handing_over
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
	}

	fn progress(&self) -> MutexGuard<'_, Progress> {
		self.progress.lock().unwrap_or_else(PoisonError::into_inner)
	}
}

struct Live {
	capture: Arc<Capture>,
	_until_released: Lease,
}

pub struct Captures {
	last_id: AtomicI64,
	live: Mutex<Vec<Live>>,
}

impl Captures {
	pub const fn new() -> Self {
		Self {
			last_id: AtomicI64::new(0),
			live: Mutex::new(Vec::new()),
		}
	}

	pub fn begin(&self, sink: PcmSink) -> Arc<Capture> {
		let id = self.last_id.fetch_add(1, Ordering::SeqCst) + 1;
		let lease = sink.lease();
		let capture = Arc::new(Capture::new(id, sink));
		self.live().push(Live {
			capture: capture.clone(),
			_until_released: lease,
		});
		capture
	}

	pub fn hand_over(&self, id: i64, buffer: &mut [u8], bytes: i32) -> bool {
		let buffer = Wiped(buffer);
		self.find(id)
			.is_some_and(|capture| capture.deliver(buffer.0, bytes))
	}

	pub fn end(&self, id: i64, end: CaptureEnd) {
		if let Some(capture) = self.find(id) {
			capture.end(end);
		}
	}

	pub fn released(&self, id: i64) {
		let released = self.find(id);
		self.forget(id);
		if let Some(capture) = released {
			capture.released();
		}
	}

	pub fn close(&self, capture: &Capture, patience: Duration) {
		if capture.close(patience) {
			self.forget(capture.id);
		}
	}

	fn forget(&self, id: i64) {
		self.live().retain(|live| live.capture.id != id);
	}

	fn find(&self, id: i64) -> Option<Arc<Capture>> {
		let live = self.live();
		let found = live.iter().find(|live| live.capture.id == id);
		found.map(|live| live.capture.clone())
	}

	fn live(&self) -> MutexGuard<'_, Vec<Live>> {
		self.live.lock().unwrap_or_else(PoisonError::into_inner)
	}
}

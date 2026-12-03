use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{
	channel, sync_channel, Receiver, RecvTimeoutError, SyncSender,
};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use zeroize::Zeroize;

use crate::voice::capture::{
	CaptureFailure, OpenError, OpenMicrophone, PcmSink,
};

pub const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
const WANTED_POLL: Duration = Duration::from_millis(50);

#[derive(Debug, PartialEq, Eq)]
pub enum Unanswered {
	TimedOut,
	Unwanted,
	Gone,
}

pub fn wait_while_wanted<T>(
	answer: &Receiver<T>,
	patience: Duration,
	wanted: impl Fn() -> bool,
) -> Result<T, Unanswered> {
	let asked = Instant::now();
	loop {
		let left = patience.saturating_sub(asked.elapsed());
		match answer.recv_timeout(left.min(WANTED_POLL)) {
			Ok(answer) => return Ok(answer),
			Err(RecvTimeoutError::Disconnected) => {
				return Err(Unanswered::Gone)
			}
			Err(RecvTimeoutError::Timeout) if !wanted() => {
				return Err(Unanswered::Unwanted)
			}
			Err(RecvTimeoutError::Timeout) if asked.elapsed() >= patience => {
				return Err(Unanswered::TimedOut)
			}
			Err(RecvTimeoutError::Timeout) => {}
		}
	}
}

pub struct Watch {
	silence: Duration,
	recheck: Duration,
	heard: Option<Instant>,
	checked: Instant,
}

impl Watch {
	pub fn new(silence: Duration, recheck: Duration) -> Self {
		Self {
			silence,
			recheck,
			heard: None,
			checked: Instant::now(),
		}
	}

	pub fn heard(&mut self) {
		self.heard = Some(Instant::now());
	}

	pub fn has_fallen_silent(&self) -> bool {
		self.heard
			.is_some_and(|heard| heard.elapsed() >= self.silence)
	}

	pub fn recheck_is_due(&mut self) -> bool {
		let due = self.checked.elapsed() >= self.recheck;
		if due {
			self.checked = Instant::now();
		}
		due
	}
}

pub struct Worker {
	closing: Arc<AtomicBool>,
	opened: Option<SyncSender<Result<(), OpenError>>>,
	sink: PcmSink,
}

impl Worker {
	pub fn deliver(&mut self, pcm: &mut [i16]) -> bool {
		if self.is_closing() {
			pcm.zeroize();
			return false;
		}
		let wanted = self.sink.hand_over(pcm);
		match self.opened.take() {
			Some(opened) => opened.send(Ok(())).is_ok() && wanted,
			None => wanted,
		}
	}

	pub fn wanted(&self) -> bool {
		!self.is_closing() && self.sink.wanted()
	}

	fn is_closing(&self) -> bool {
		self.closing.load(Ordering::SeqCst)
	}

	fn report<T: Into<OpenError> + Into<CaptureFailure>>(mut self, trouble: T) {
		if self.is_closing() {
			return;
		}
		match self.opened.take() {
			Some(opened) => {
				let _ = opened.send(Err(trouble.into()));
			}
			None => self.sink.fail(trouble.into()),
		}
	}
}

pub struct CaptureThread {
	wake: Box<dyn Fn() + Send>,
	closing: Arc<AtomicBool>,
	exited: Receiver<()>,
	thread: Option<JoinHandle<()>>,
}

impl CaptureThread {
	pub fn start<T: Into<OpenError> + Into<CaptureFailure>>(
		first_buffer: Duration,
		sink: PcmSink,
		wake: impl Fn() + Send + 'static,
		capture: impl FnOnce(&mut Worker) -> Result<(), T> + Send + 'static,
	) -> Result<Self, OpenError> {
		let (opened, opening) = sync_channel(1);
		let (exiting, exited) = channel::<()>();
		let closing = Arc::new(AtomicBool::new(false));
		let session = sink.clone();
		let lease = sink.lease();
		let mut worker = Worker {
			closing: closing.clone(),
			opened: Some(opened),
			sink,
		};
		let thread = thread::Builder::new()
			.name("voice-capture".to_owned())
			.spawn(move || {
				let _lease = lease;
				let _exiting = exiting;
				if let Err(trouble) = capture(&mut worker) {
					worker.report(trouble);
				}
			})
			.map_err(|error| OpenError::Failed(error.to_string()))?;
		let microphone = Self {
			wake: Box::new(wake),
			closing,
			exited,
			thread: Some(thread),
		};
		let opened =
			wait_while_wanted(&opening, first_buffer, || session.wanted());
		let reason = match opened {
			Ok(outcome) => return outcome.map(|()| microphone),
			Err(Unanswered::TimedOut) => "no sound arrived from the microphone",
			Err(Unanswered::Unwanted) => "the recording already ended",
			Err(Unanswered::Gone) => "the capture thread stopped",
		};
		Err(OpenError::Failed(reason.to_owned()))
	}

	fn stop(&mut self) {
		self.closing.store(true, Ordering::SeqCst);
		(self.wake)();
		let Some(thread) = self.thread.take() else {
			return;
		};
		if thread.thread().id() == thread::current().id() {
			return;
		}
		if self.exited.recv_timeout(CLOSE_TIMEOUT)
			== Err(RecvTimeoutError::Disconnected)
		{
			let _ = thread.join();
		}
	}
}

impl OpenMicrophone for CaptureThread {
	fn close(mut self: Box<Self>) {
		self.stop();
	}
}

impl Drop for CaptureThread {
	fn drop(&mut self) {
		self.stop();
	}
}

#[cfg(test)]
mod tests {
	use std::sync::atomic::AtomicUsize;
	use std::sync::{Mutex, Weak};

	use super::*;
	use crate::voice::capture::PcmReceiver;

	const LONG_ENOUGH: Duration = Duration::from_secs(10);

	#[derive(Debug, Clone, Copy)]
	struct Trouble;

	impl From<Trouble> for OpenError {
		fn from(_: Trouble) -> Self {
			Self::Busy
		}
	}

	impl From<Trouble> for CaptureFailure {
		fn from(_: Trouble) -> Self {
			Self::Interrupted
		}
	}

	#[derive(Default)]
	struct Counted {
		buffers: AtomicUsize,
		failures: Mutex<Vec<CaptureFailure>>,
		over: AtomicBool,
	}

	impl PcmReceiver for Counted {
		fn receive(&self, _pcm: &[i16]) -> bool {
			self.buffers.fetch_add(1, Ordering::SeqCst);
			true
		}

		fn fail(&self, failure: CaptureFailure) {
			self.failures.lock().expect("failures").push(failure);
		}

		fn wanted(&self) -> bool {
			!self.over.load(Ordering::SeqCst)
		}
	}

	fn start(
		first_buffer: Duration,
		receiver: &Arc<Counted>,
		capture: impl FnOnce(&mut Worker) -> Result<(), Trouble> + Send + 'static,
	) -> Result<CaptureThread, OpenError> {
		CaptureThread::start(
			first_buffer,
			PcmSink::new(receiver.clone()),
			|| {},
			capture,
		)
	}

	fn start_open(
		receiver: &Arc<Counted>,
		capture: impl FnOnce(&mut Worker) -> Result<(), Trouble> + Send + 'static,
	) -> CaptureThread {
		start(LONG_ENOUGH, receiver, capture).expect("an open microphone")
	}

	fn wait_until_closing(worker: &Worker) {
		while !worker.is_closing() {
			thread::sleep(Duration::from_millis(1));
		}
	}

	#[test]
	fn trouble_before_the_first_buffer_is_the_outcome_of_opening() {
		let receiver = Arc::new(Counted::default());

		let opened = start(LONG_ENOUGH, &receiver, |_| Err(Trouble));

		assert_eq!(opened.err(), Some(OpenError::Busy));
		assert_eq!(*receiver.failures.lock().expect("failures"), []);
	}

	#[test]
	fn trouble_after_the_first_buffer_is_reported_once() {
		let receiver = Arc::new(Counted::default());
		let (proceed, proceeding) = channel::<()>();
		let microphone = start_open(&receiver, move |worker| {
			worker.deliver(&mut [1]);
			let _ = proceeding.recv();
			Err(Trouble)
		});

		drop(proceed);
		let exited = microphone.exited.recv_timeout(LONG_ENOUGH);
		drop(microphone);

		assert_eq!(exited, Err(RecvTimeoutError::Disconnected));
		assert_eq!(
			*receiver.failures.lock().expect("failures"),
			[CaptureFailure::Interrupted]
		);
	}

	#[test]
	fn trouble_caused_by_closing_is_not_reported() {
		let receiver = Arc::new(Counted::default());
		let microphone = start_open(&receiver, |worker| {
			worker.deliver(&mut [1]);
			wait_until_closing(worker);
			Err(Trouble)
		});

		Box::new(microphone).close();

		assert_eq!(*receiver.failures.lock().expect("failures"), []);
	}

	#[test]
	fn audio_captured_after_closing_is_wiped_and_never_handed_over() {
		let receiver = Arc::new(Counted::default());
		let (left, leftover) = channel();
		let microphone = start_open(&receiver, move |worker| {
			worker.deliver(&mut [1]);
			wait_until_closing(worker);
			let mut late = [7, 7];
			let wanted = worker.deliver(&mut late);
			let _ = left.send((wanted, late));
			Ok(())
		});

		Box::new(microphone).close();

		assert_eq!(leftover.recv(), Ok((false, [0, 0])));
		assert_eq!(receiver.buffers.load(Ordering::SeqCst), 1);
	}

	#[test]
	fn opening_that_gave_up_tells_the_thread_to_stop() {
		let receiver = Arc::new(Counted::default());
		let (stopped, stopping) = channel();

		let opened = start(Duration::ZERO, &receiver, move |worker| {
			wait_until_closing(worker);
			let _ = stopped.send(worker.deliver(&mut [1]));
			Ok(())
		});

		assert!(matches!(opened.err(), Some(OpenError::Failed(_))));
		assert_eq!(stopping.recv(), Ok(false));
		assert_eq!(receiver.buffers.load(Ordering::SeqCst), 0);
	}

	#[test]
	fn closing_does_not_wait_forever_for_a_stuck_device() {
		let receiver = Arc::new(Counted::default());
		let (release, released) = channel::<()>();
		let (late, delivered) = channel();
		let microphone = start_open(&receiver, move |worker| {
			worker.deliver(&mut [1]);
			let _ = released.recv();
			let _ = late.send(worker.deliver(&mut [2]));
			Ok(())
		});

		let closing = Instant::now();
		Box::new(microphone).close();
		let took = closing.elapsed();
		drop(release);

		assert!(took >= CLOSE_TIMEOUT && took < LONG_ENOUGH, "{took:?}");
		assert_eq!(delivered.recv(), Ok(false));
		assert_eq!(receiver.buffers.load(Ordering::SeqCst), 1);
	}

	#[test]
	fn a_session_that_ends_while_opening_frees_the_device_at_once() {
		let receiver = Arc::new(Counted::default());
		let session = receiver.clone();
		let (stopped, stopping) = channel();

		let opening = Instant::now();
		let opened = start(LONG_ENOUGH, &receiver, move |worker| {
			session.over.store(true, Ordering::SeqCst);
			wait_until_closing(worker);
			let _ = stopped.send(());
			Ok(())
		});

		assert!(matches!(opened.err(), Some(OpenError::Failed(_))));
		assert_eq!(stopping.recv(), Ok(()));
		assert!(opening.elapsed() < LONG_ENOUGH / 2);
	}

	#[test]
	fn a_worker_is_wanted_until_the_session_ends_or_the_microphone_closes() {
		let receiver = Arc::new(Counted::default());
		let session = receiver.clone();
		let (seen, wanted) = channel();
		let microphone = start_open(&receiver, move |worker| {
			let _ = seen.send(worker.wanted());
			session.over.store(true, Ordering::SeqCst);
			let _ = seen.send(worker.wanted());
			session.over.store(false, Ordering::SeqCst);
			worker.deliver(&mut [1]);
			wait_until_closing(worker);
			let _ = seen.send(worker.wanted());
			Ok(())
		});

		Box::new(microphone).close();

		assert_eq!(wanted.iter().collect::<Vec<_>>(), [true, false, false]);
	}

	fn leased(receiver: &Arc<Counted>) -> (PcmSink, Weak<()>) {
		let turn = Arc::new(());
		let taken = Arc::downgrade(&turn);
		(PcmSink::new(receiver.clone()).holding(turn), taken)
	}

	#[test]
	fn the_turn_is_free_once_the_microphone_closed() {
		let (sink, taken) = leased(&Arc::default());
		let microphone = CaptureThread::start(
			LONG_ENOUGH,
			sink,
			|| {},
			|worker| {
				worker.deliver(&mut [1]);
				wait_until_closing(worker);
				Ok::<(), Trouble>(())
			},
		)
		.expect("an open microphone");
		assert!(taken.upgrade().is_some());

		Box::new(microphone).close();

		assert!(taken.upgrade().is_none());
	}

	#[test]
	fn a_stuck_device_keeps_its_turn_until_it_is_really_gone() {
		let (sink, taken) = leased(&Arc::default());
		let (release, released) = channel::<()>();
		let microphone = CaptureThread::start(
			LONG_ENOUGH,
			sink,
			|| {},
			move |worker| {
				worker.deliver(&mut [1]);
				let _ = released.recv();
				Ok::<(), Trouble>(())
			},
		)
		.expect("an open microphone");

		Box::new(microphone).close();

		assert!(taken.upgrade().is_some());
		drop(release);
		let released = Instant::now();
		while taken.upgrade().is_some() && released.elapsed() < LONG_ENOUGH {
			thread::sleep(Duration::from_millis(1));
		}
		assert!(taken.upgrade().is_none());
	}

	#[test]
	fn opening_that_gave_up_on_a_stuck_device_keeps_its_turn() {
		let (sink, taken) = leased(&Arc::default());
		let (release, released) = channel::<()>();

		let opened = CaptureThread::start(
			Duration::ZERO,
			sink,
			|| {},
			move |_| {
				let _ = released.recv();
				Ok::<(), Trouble>(())
			},
		);

		assert!(opened.is_err());
		assert!(taken.upgrade().is_some());
		drop(release);
	}

	#[test]
	fn an_answer_is_waited_for_only_as_long_as_it_is_wanted() {
		let (answer, answered) = channel();
		let quiet = Duration::from_millis(120);

		let asked = Instant::now();
		let late = wait_while_wanted::<u8>(&answered, quiet, || true);
		assert_eq!(late, Err(Unanswered::TimedOut));
		assert!(asked.elapsed() >= quiet);

		let asked = Instant::now();
		let unwanted = wait_while_wanted(&answered, LONG_ENOUGH, || false);
		assert_eq!(unwanted, Err(Unanswered::Unwanted));
		assert!(asked.elapsed() < LONG_ENOUGH / 2);

		answer.send(7).expect("receiver");
		assert_eq!(wait_while_wanted(&answered, quiet, || false), Ok(7));

		drop(answer);
		let gone = wait_while_wanted(&answered, LONG_ENOUGH, || true);
		assert_eq!(gone, Err(Unanswered::Gone));
	}

	#[test]
	fn silence_counts_only_after_the_first_sound() {
		let mut watch = Watch::new(Duration::ZERO, LONG_ENOUGH);
		assert!(!watch.has_fallen_silent());

		watch.heard();
		assert!(watch.has_fallen_silent());

		let mut watch = Watch::new(LONG_ENOUGH, LONG_ENOUGH);
		watch.heard();
		assert!(!watch.has_fallen_silent());
	}

	#[test]
	fn a_recheck_is_due_once_per_interval() {
		let interval = Duration::from_millis(20);
		let mut watch = Watch::new(LONG_ENOUGH, interval);
		let started = watch.checked;

		thread::sleep(interval);

		assert!(watch.recheck_is_due());
		assert!(watch.checked > started);
		assert!(!Watch::new(LONG_ENOUGH, LONG_ENOUGH).recheck_is_due());
	}
}

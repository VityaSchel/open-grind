use std::sync::{mpsc, Weak};
use std::time::Instant;

use super::super::PcmReceiver;
use super::*;

const SOON: Duration = Duration::from_millis(20);
const LATE: Duration = Duration::from_secs(5);

#[repr(align(2))]
struct DeviceBuffer([u8; 8]);

impl DeviceBuffer {
	fn of(samples: [i16; 4]) -> Self {
		let mut bytes = [0; 8];
		for (pair, sample) in bytes.chunks_mut(2).zip(samples) {
			pair.copy_from_slice(&sample.to_ne_bytes());
		}
		Self(bytes)
	}
}

type OnReceive = Box<dyn Fn() -> bool + Send + Sync>;

struct Listener {
	heard: Mutex<Vec<i16>>,
	failures: Mutex<Vec<CaptureFailure>>,
	is_over: AtomicBool,
	on_receive: OnReceive,
}

impl Listener {
	fn new() -> Arc<Self> {
		Self::with(Box::new(|| true))
	}

	fn with(on_receive: OnReceive) -> Arc<Self> {
		Arc::new(Self {
			heard: Mutex::default(),
			failures: Mutex::default(),
			is_over: AtomicBool::new(false),
			on_receive,
		})
	}

	fn heard(&self) -> Vec<i16> {
		self.heard.lock().expect("heard").clone()
	}

	fn end_the_session(&self) {
		self.is_over.store(true, Ordering::SeqCst);
	}

	fn failures(&self) -> Vec<CaptureFailure> {
		self.failures.lock().expect("failures").clone()
	}
}

impl PcmReceiver for Listener {
	fn receive(&self, pcm: &[i16]) -> bool {
		self.heard.lock().expect("heard").extend_from_slice(pcm);
		(self.on_receive)()
	}

	fn fail(&self, failure: CaptureFailure) {
		self.failures.lock().expect("failures").push(failure);
	}

	fn wanted(&self) -> bool {
		!self.is_over.load(Ordering::SeqCst)
	}
}

fn begun(captures: &Captures, listener: &Arc<Listener>) -> (Arc<Capture>, i64) {
	let capture = captures.begin(PcmSink::new(listener.clone()));
	let id = capture.id();
	(capture, id)
}

fn hand_over(captures: &Captures, id: i64) -> bool {
	captures.hand_over(id, &mut DeviceBuffer::of([1, 2, 3, 4]).0, 8)
}

fn ask_whether_wanted(captures: &Captures, id: i64) -> bool {
	captures.hand_over(id, &mut DeviceBuffer::of([0; 4]).0, 0)
}

fn bring_the_device_up(captures: &Captures, id: i64) {
	let wanted = thread::scope(|scope| {
		scope
			.spawn(|| ask_whether_wanted(captures, id))
			.join()
			.expect("device")
	});
	assert!(wanted);
}

fn begun_holding_the_only_microphone(
	captures: &Captures,
) -> (Arc<Capture>, i64, Weak<()>) {
	let permit = Arc::new(());
	let taken = Arc::downgrade(&permit);
	let sink = PcmSink::new(Listener::new()).holding(permit);
	let capture = captures.begin(sink);
	let id = capture.id();
	(capture, id, taken)
}

#[test]
fn the_filled_part_of_the_buffer_is_handed_over_and_all_of_it_wiped() {
	let captures = Captures::new();
	let listener = Listener::new();
	let (_, id) = begun(&captures, &listener);
	let mut buffer = DeviceBuffer::of([7, -7, 9, 9]);

	assert!(captures.hand_over(id, &mut buffer.0, 4));

	assert_eq!(listener.heard(), [7, -7]);
	assert_eq!(buffer.0, [0; 8]);
}

#[test]
fn audio_of_a_capture_nobody_knows_is_wiped_and_refused() {
	let mut buffer = DeviceBuffer::of([7; 4]);
	assert!(!Captures::new().hand_over(1, &mut buffer.0, 8));
	assert_eq!(buffer.0, [0; 8]);
}

#[test]
fn held_back_audio_is_wiped_without_being_handed_over() {
	let captures = Captures::new();
	let listener = Listener::new();
	let (_, id) = begun(&captures, &listener);
	let mut buffer = DeviceBuffer::of([7; 4]);

	assert!(captures.hand_over(id, &mut buffer.0, 0));

	assert_eq!(buffer.0, [0; 8]);
	assert_eq!(listener.heard(), [0_i16; 0]);
}

#[test]
fn audio_is_wiped_when_the_receiver_panics() {
	let captures = Captures::new();
	let listener = Listener::with(Box::new(|| panic!("receiver")));
	let (_, id) = begun(&captures, &listener);
	let mut buffer = DeviceBuffer::of([7; 4]);

	let panicked =
		std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
			captures.hand_over(id, &mut buffer.0, 8)
		}));

	assert!(panicked.is_err());
	assert_eq!(buffer.0, [0; 8]);
}

#[test]
fn audio_reaches_only_the_capture_it_belongs_to() {
	let captures = Captures::new();
	let (first, second) = (Listener::new(), Listener::new());
	let (first_capture, first_id) = begun(&captures, &first);
	let (_, second_id) = begun(&captures, &second);
	first_capture.stop();

	assert!(!hand_over(&captures, first_id));
	assert!(hand_over(&captures, second_id));

	assert_eq!(first.heard(), [0_i16; 0]);
	assert_eq!(second.heard(), [1, 2, 3, 4]);
}

#[test]
fn a_byte_count_the_buffer_cannot_hold_fails_the_capture() {
	for bytes in [-1, 3, 10, i32::MIN, i32::MAX] {
		let captures = Captures::new();
		let listener = Listener::new();
		let (_, id) = begun(&captures, &listener);
		assert!(hand_over(&captures, id));
		let mut buffer = DeviceBuffer::of([7; 4]);

		assert!(!captures.hand_over(id, &mut buffer.0, bytes), "{bytes}");

		assert_eq!(buffer.0, [0; 8], "{bytes}");
		assert_eq!(listener.heard(), [1, 2, 3, 4], "{bytes}");
		assert_eq!(
			listener.failures(),
			[CaptureEnd::Failed.failure()],
			"{bytes}"
		);
	}
}

#[test]
fn a_misaligned_buffer_is_never_read_as_samples() {
	let captures = Captures::new();
	let listener = Listener::new();
	let (_, id) = begun(&captures, &listener);
	let mut buffer = DeviceBuffer::of([7; 4]);

	assert!(!captures.hand_over(id, &mut buffer.0[1..], 4));

	assert_eq!(listener.heard(), [0_i16; 0]);
	assert_eq!(buffer.0[1..], [0; 7]);
}

#[test]
fn opening_succeeds_once_the_first_audio_arrived() {
	let captures = Captures::new();
	let (capture, id) = begun(&captures, &Listener::new());
	assert!(hand_over(&captures, id));
	assert_eq!(capture.wait_for_audio(LATE), Ok(()));
}

#[test]
fn opening_waits_for_audio_that_arrives_later() {
	let captures = Arc::new(Captures::new());
	let (capture, id) = begun(&captures, &Listener::new());
	let device = {
		let captures = captures.clone();
		thread::spawn(move || {
			thread::sleep(SOON);
			hand_over(&captures, id)
		})
	};
	let began = Instant::now();
	assert_eq!(capture.wait_for_audio(LATE), Ok(()));
	assert!(began.elapsed() < LATE);
	assert!(device.join().expect("device"));
}

#[test]
fn a_read_without_audio_does_not_count_as_open() {
	let captures = Captures::new();
	let (capture, id) = begun(&captures, &Listener::new());
	assert!(ask_whether_wanted(&captures, id));
	assert!(matches!(
		capture.wait_for_audio(SOON),
		Err(OpenError::Failed(_))
	));
}

#[test]
fn audio_that_arrives_after_opening_gave_up_does_not_open_it() {
	let captures = Captures::new();
	let listener = Listener::new();
	let (capture, id) = begun(&captures, &listener);

	let gave_up = capture.wait_for_audio(Duration::ZERO);

	assert!(gave_up.is_err());
	assert!(!hand_over(&captures, id));
	assert_eq!(listener.heard(), [0_i16; 0]);
	assert_eq!(capture.wait_for_audio(Duration::ZERO), gave_up);
}

#[test]
fn an_end_before_any_audio_refuses_the_opening_and_fails_nothing() {
	for (end, refusal) in [
		(CaptureEnd::NoMicrophone, OpenError::NoMicrophone),
		(CaptureEnd::DeviceLost, OpenError::NoMicrophone),
		(CaptureEnd::Blocked, OpenError::Blocked),
		(CaptureEnd::Muted, OpenError::Muted),
		(CaptureEnd::Busy, OpenError::Busy),
		(CaptureEnd::Silenced, OpenError::Busy),
		(CaptureEnd::Interrupted, OpenError::Busy),
		(CaptureEnd::Hidden, OpenError::Hidden),
	] {
		let captures = Captures::new();
		let listener = Listener::new();
		let (capture, id) = begun(&captures, &listener);

		captures.end(id, end);

		assert_eq!(capture.wait_for_audio(LATE), Err(refusal), "{end:?}");
		assert_eq!(listener.failures(), [], "{end:?}");
		assert!(!hand_over(&captures, id), "{end:?}");
	}
}

#[test]
fn an_end_after_the_first_audio_fails_the_capture_once() {
	for (end, failure) in [
		(CaptureEnd::DeviceLost, CaptureFailure::DeviceLost),
		(CaptureEnd::NoMicrophone, CaptureFailure::DeviceLost),
		(CaptureEnd::Silenced, CaptureFailure::Silenced),
		(CaptureEnd::Muted, CaptureFailure::Silenced),
		(CaptureEnd::Interrupted, CaptureFailure::Interrupted),
		(CaptureEnd::Busy, CaptureFailure::Interrupted),
		(CaptureEnd::Hidden, CaptureFailure::Hidden),
	] {
		let captures = Captures::new();
		let listener = Listener::new();
		let (_, id) = begun(&captures, &listener);
		hand_over(&captures, id);

		captures.end(id, end);
		captures.end(id, CaptureEnd::Failed);

		assert_eq!(listener.failures(), [failure], "{end:?}");
		assert!(!hand_over(&captures, id), "{end:?}");
	}
}

#[test]
fn a_receiver_that_wants_no_more_audio_is_not_called_again() {
	let captures = Captures::new();
	let listener = Listener::with(Box::new(|| false));
	let (_, id) = begun(&captures, &listener);

	assert!(!hand_over(&captures, id));
	assert!(!hand_over(&captures, id));

	assert_eq!(listener.heard(), [1, 2, 3, 4]);
}

#[test]
fn a_device_that_dies_without_a_word_fails_the_capture() {
	let captures = Captures::new();
	let listener = Listener::new();
	let (_, id) = begun(&captures, &listener);
	hand_over(&captures, id);

	captures.released(id);

	assert_eq!(listener.failures(), [CaptureEnd::Failed.failure()]);
}

#[test]
fn a_released_capture_that_never_heard_anything_does_not_open() {
	let captures = Captures::new();
	let listener = Listener::new();
	let (capture, id) = begun(&captures, &listener);

	captures.released(id);

	assert!(capture.wait_for_audio(Duration::ZERO).is_err());
	assert_eq!(listener.failures(), []);
}

#[test]
fn closing_returns_only_after_the_microphone_is_released() {
	let captures = Arc::new(Captures::new());
	let (capture, id) = begun(&captures, &Listener::new());
	let released = Arc::new(AtomicBool::new(false));
	bring_the_device_up(&captures, id);
	let device = {
		let (captures, released) = (captures.clone(), released.clone());
		thread::spawn(move || {
			thread::sleep(SOON);
			released.store(true, Ordering::SeqCst);
			captures.released(id);
		})
	};

	let began = Instant::now();
	assert!(capture.close(LATE));

	assert!(released.load(Ordering::SeqCst));
	assert!(began.elapsed() < LATE);
	device.join().expect("device");
}

#[test]
fn closing_a_released_microphone_returns_at_once() {
	let captures = Captures::new();
	let (capture, id) = begun(&captures, &Listener::new());
	bring_the_device_up(&captures, id);
	captures.released(id);
	let began = Instant::now();

	assert!(capture.close(LATE));

	assert!(began.elapsed() < LATE);
}

#[test]
fn closing_gives_up_on_a_device_that_never_lets_go() {
	let captures = Captures::new();
	let listener = Listener::new();
	let (capture, id) = begun(&captures, &listener);
	bring_the_device_up(&captures, id);

	assert!(!capture.close(SOON));

	assert!(!hand_over(&captures, id));
	assert_eq!(listener.heard(), [0_i16; 0]);
}

#[test]
fn a_device_that_never_lets_go_keeps_the_only_microphone_taken() {
	let captures = Captures::new();
	let (capture, id, taken) = begun_holding_the_only_microphone(&captures);
	bring_the_device_up(&captures, id);

	captures.close(&capture, Duration::ZERO);
	drop(capture);
	assert!(taken.upgrade().is_some());
	assert!(!hand_over(&captures, id));

	captures.released(id);
	assert!(taken.upgrade().is_none());
}

#[test]
fn a_released_device_gives_the_only_microphone_back() {
	let captures = Captures::new();
	let (capture, id, taken) = begun_holding_the_only_microphone(&captures);
	bring_the_device_up(&captures, id);
	captures.released(id);

	captures.close(&capture, LATE);
	drop(capture);

	assert!(taken.upgrade().is_none());
}

#[test]
fn a_capture_closed_by_its_own_device_keeps_the_microphone_until_released() {
	let captures = Arc::new(Captures::new());
	let held: Arc<OnceLock<Arc<Capture>>> = Arc::default();
	let listener = {
		let (captures, held) = (captures.clone(), held.clone());
		Listener::with(Box::new(move || {
			captures.close(held.get().expect("capture"), LATE);
			true
		}))
	};
	let (capture, id) = begun(&captures, &listener);
	assert!(held.set(capture).is_ok());

	assert!(!hand_over(&captures, id));
	assert!(captures.find(id).is_some());

	captures.released(id);
	assert!(captures.find(id).is_none());
}

#[test]
fn a_capture_whose_device_never_came_up_is_forgotten_without_waiting() {
	let captures = Captures::new();
	let (capture, id, taken) = begun_holding_the_only_microphone(&captures);
	let began = Instant::now();

	captures.close(&capture, LATE);
	drop(capture);

	assert!(began.elapsed() < LATE);
	assert!(taken.upgrade().is_none());
	assert!(!ask_whether_wanted(&captures, id));
}

#[test]
fn a_device_that_comes_up_while_closing_is_refused_or_waited_for() {
	for _ in 0..500 {
		let captures = Arc::new(Captures::new());
		let (capture, id) = begun(&captures, &Listener::new());
		let device = {
			let captures = captures.clone();
			thread::spawn(move || ask_whether_wanted(&captures, id))
		};

		let has_no_device = capture.close(Duration::ZERO);

		let comes_up = device.join().expect("device");
		assert!(!(has_no_device && comes_up));
	}
}

#[test]
fn a_session_that_is_over_wants_no_device_and_no_audio() {
	let captures = Captures::new();
	let listener = Listener::new();
	let (_, id) = begun(&captures, &listener);
	assert!(ask_whether_wanted(&captures, id));

	listener.end_the_session();

	assert!(!ask_whether_wanted(&captures, id));
	assert!(!hand_over(&captures, id));
	assert_eq!(listener.heard(), [0_i16; 0]);
}

#[test]
fn opening_gives_up_as_soon_as_the_session_is_over() {
	let captures = Captures::new();
	let listener = Listener::new();
	let (capture, _) = begun(&captures, &listener);
	let ending = {
		let listener = listener.clone();
		thread::spawn(move || {
			thread::sleep(SOON);
			listener.end_the_session();
		})
	};
	let began = Instant::now();

	assert!(capture.wait_for_audio(LATE).is_err());

	assert!(began.elapsed() < LATE / 5);
	ending.join().expect("ending");
	assert_eq!(listener.failures(), []);
}

#[test]
fn a_session_that_is_over_hears_nothing_about_its_device() {
	for end in [CaptureEnd::DeviceLost, CaptureEnd::Hidden] {
		let captures = Captures::new();
		let listener = Listener::new();
		let (_, id) = begun(&captures, &listener);
		hand_over(&captures, id);

		listener.end_the_session();
		captures.end(id, end);
		captures.released(id);

		assert_eq!(listener.failures(), [], "{end:?}");
	}
}

#[test]
fn closing_waits_for_audio_that_is_being_handed_over() {
	let (entered, has_entered) = mpsc::channel();
	let handed_over = Arc::new(AtomicBool::new(false));
	let listener = {
		let handed_over = handed_over.clone();
		Listener::with(Box::new(move || {
			entered.send(()).expect("entered");
			thread::sleep(SOON);
			handed_over.store(true, Ordering::SeqCst);
			true
		}))
	};
	let captures = Arc::new(Captures::new());
	let (capture, id) = begun(&captures, &listener);
	let device = {
		let captures = captures.clone();
		thread::spawn(move || hand_over(&captures, id))
	};
	has_entered.recv().expect("audio");

	capture.close(Duration::ZERO);

	assert!(handed_over.load(Ordering::SeqCst));
	assert!(!device.join().expect("device"));
}

#[test]
fn closing_from_inside_the_receiver_does_not_deadlock() {
	let captures = Captures::new();
	let held: Arc<OnceLock<Arc<Capture>>> = Arc::default();
	let listener = {
		let held = held.clone();
		Listener::with(Box::new(move || {
			held.get().expect("capture").close(LATE);
			true
		}))
	};
	let (capture, id) = begun(&captures, &listener);
	assert!(held.set(capture).is_ok());
	let began = Instant::now();

	assert!(!hand_over(&captures, id));

	assert!(began.elapsed() < LATE);
}

#[test]
fn nothing_that_happens_after_closing_is_reported() {
	let captures = Captures::new();
	let listener = Listener::new();
	let (capture, id) = begun(&captures, &listener);
	hand_over(&captures, id);
	capture.close(Duration::ZERO);

	captures.end(id, CaptureEnd::DeviceLost);
	captures.released(id);

	assert_eq!(listener.failures(), []);
}

#[test]
fn a_released_capture_gets_no_audio_and_no_failure_any_more() {
	let captures = Captures::new();
	let listener = Listener::new();
	let (capture, id) = begun(&captures, &listener);
	capture.close(Duration::ZERO);
	captures.released(id);

	captures.end(id, CaptureEnd::Hidden);

	assert!(captures.find(id).is_none());
	assert!(!hand_over(&captures, id));
	assert_eq!(listener.failures(), []);
}

#[test]
fn an_unknown_code_or_state_is_a_failure() {
	for code in [0, 10, -1, i32::MAX] {
		assert_eq!(CaptureEnd::from_code(code), CaptureEnd::Failed);
	}
	for state in ["", "Granted", "maybe"] {
		assert!(
			matches!(access_of(state), Err(OpenError::Failed(_))),
			"{state}"
		);
	}
}

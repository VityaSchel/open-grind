use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

use super::*;
use crate::voice::capture::{CaptureFailure, PcmReceiver, PcmSink};

const PATIENCE: Duration = Duration::from_secs(2);

struct Listener {
	received: Mutex<Vec<i16>>,
	failures: Mutex<Vec<CaptureFailure>>,
	wants: AtomicBool,
	on_receive: Box<dyn Fn() + Send + Sync>,
}

impl PcmReceiver for Listener {
	fn receive(&self, pcm: &[i16]) -> bool {
		(self.on_receive)();
		lock(&self.received).extend_from_slice(pcm);
		self.wants.load(Ordering::SeqCst)
	}

	fn fail(&self, failure: CaptureFailure) {
		lock(&self.failures).push(failure);
	}

	fn wanted(&self) -> bool {
		self.wants.load(Ordering::SeqCst)
	}
}

fn listener(
	on_receive: impl Fn() + Send + Sync + 'static,
) -> (Arc<Listener>, Arc<Feed>) {
	let listener = Arc::new(Listener {
		received: Mutex::default(),
		failures: Mutex::default(),
		wants: AtomicBool::new(true),
		on_receive: Box::new(on_receive),
	});
	let feed = Feed::new(PcmSink::new(listener.clone()));
	(listener, feed)
}

struct Device {
	released: Sender<()>,
	slowness: Duration,
}

impl Drop for Device {
	fn drop(&mut self) {
		thread::sleep(self.slowness);
		let _ = self.released.send(());
	}
}

fn device(slowness: Duration) -> (Device, Receiver<()>) {
	let (released, observed) = mpsc::channel();
	(Device { released, slowness }, observed)
}

fn pour(feed: &Feed, sample: i16) -> bool {
	let mut pcm = [sample; 4];
	let wanted = feed.accept(|| &mut pcm);
	assert_eq!(pcm, [0; 4]);
	wanted
}

fn open_with(
	feed: &Arc<Feed>,
	device: Device,
) -> Result<Box<dyn OpenMicrophone>, OpenError> {
	record(Arc::clone(feed), (), move |feed| {
		pour(feed, 1);
		Ok(device)
	})
}

#[test]
fn opening_returns_once_audio_arrives() {
	let (listener, feed) = listener(|| {});
	let (device, released) = device(Duration::ZERO);

	let open = open_with(&feed, device).expect("open");

	assert_eq!(*lock(&listener.received), [1; 4]);
	assert!(released.try_recv().is_err());
	open.close();
}

#[test]
fn opening_without_any_audio_gives_up_and_releases_the_device() {
	let (listener, feed) = listener(|| {});
	let (device, released) = device(Duration::ZERO);
	let began = Instant::now();

	let refusal = record(feed, (), move |_| Ok(device)).err();

	assert!(matches!(refusal, Some(OpenError::Failed(_))));
	assert!(began.elapsed() >= OPEN_TIMEOUT);
	assert!(began.elapsed() < OPEN_TIMEOUT + PATIENCE);
	assert!(released.try_recv().is_ok());
	assert!(lock(&listener.failures).is_empty());
}

#[test]
fn an_empty_buffer_does_not_count_as_audio() {
	let (listener, feed) = listener(|| {});

	assert!(feed.accept(|| &mut []));

	assert!(feed.until_heard(Instant::now()).is_err());
	assert!(!feed.is_live());
	assert!(feed.wanted());
	assert!(lock(&listener.received).is_empty());
}

#[test]
fn an_empty_buffer_for_an_ended_session_stops_the_device() {
	let (listener, feed) = listener(|| {});
	listener.wants.store(false, Ordering::SeqCst);

	assert!(!feed.accept(|| &mut []));

	assert!(!feed.wanted());
	assert!(feed.own().is_none());
}

#[test]
fn an_opening_the_session_no_longer_wants_frees_the_device_at_once() {
	let (listener, feed) = listener(|| {});
	let (device, released) = device(Duration::ZERO);
	let ending = thread::spawn({
		let listener = Arc::clone(&listener);
		move || {
			thread::sleep(Duration::from_millis(100));
			listener.wants.store(false, Ordering::SeqCst);
		}
	});
	let began = Instant::now();

	let refusal = record(feed, (), move |_| Ok(device)).err();

	assert!(matches!(refusal, Some(OpenError::Failed(_))));
	assert!(began.elapsed() < OPEN_TIMEOUT / 2);
	assert!(released.try_recv().is_ok());
	assert!(ending.join().is_ok());
}

#[test]
fn the_device_of_an_ended_session_is_never_touched() {
	let (listener, feed) = listener(|| {});
	let touched = Arc::new(AtomicBool::new(false));
	listener.wants.store(false, Ordering::SeqCst);
	let began = Instant::now();

	let refusal = record(feed, (), {
		let touched = Arc::clone(&touched);
		move |_| {
			touched.store(true, Ordering::SeqCst);
			Ok(())
		}
	})
	.err();

	assert!(matches!(refusal, Some(OpenError::Failed(_))));
	assert!(!touched.load(Ordering::SeqCst));
	assert!(began.elapsed() < OPEN_TIMEOUT / 2);
}

#[test]
fn a_step_of_the_opening_asks_whether_the_session_still_wants_it() {
	let (listener, feed) = listener(|| {});
	assert_eq!(feed.still_wanted(), Ok(()));

	listener.wants.store(false, Ordering::SeqCst);

	assert!(matches!(feed.still_wanted(), Err(OpenError::Failed(_))));
}

#[test]
fn a_refused_device_refuses_the_opening() {
	let (listener, feed) = listener(|| {});

	let refusal =
		record(feed, (), |_| Err::<Device, _>(OpenError::NoMicrophone)).err();

	assert_eq!(refusal, Some(OpenError::NoMicrophone));
	assert!(lock(&listener.failures).is_empty());
}

#[test]
fn closing_waits_until_the_device_is_released() {
	let (_listener, feed) = listener(|| {});
	let (device, released) = device(Duration::from_millis(200));
	let open = open_with(&feed, device).expect("open");

	open.close();

	assert!(released.try_recv().is_ok());
}

#[test]
fn dropping_an_open_microphone_releases_the_device() {
	let (_listener, feed) = listener(|| {});
	let (device, released) = device(Duration::from_millis(100));

	drop(open_with(&feed, device).expect("open"));

	assert!(released.try_recv().is_ok());
}

#[test]
fn nothing_is_handed_over_after_closing() {
	let (listener, feed) = listener(|| {});
	let (device, _released) = device(Duration::ZERO);
	open_with(&feed, device).expect("open").close();

	assert!(!pour(&feed, 2));

	assert_eq!(*lock(&listener.received), [1; 4]);
}

#[test]
fn no_failure_is_reported_after_closing() {
	let (listener, feed) = listener(|| {});
	let (device, _released) = device(Duration::ZERO);
	open_with(&feed, device).expect("open").close();

	feed.fail(CaptureFailure::DeviceLost);

	assert!(lock(&listener.failures).is_empty());
}

#[test]
fn closing_waits_for_the_buffer_being_handed_over() {
	let (entered, inside) = mpsc::channel();
	let (leave, left) = mpsc::channel::<()>();
	let left = Mutex::new(left);
	let finished = Arc::new(AtomicBool::new(false));
	let (_listener, feed) = listener({
		let finished = Arc::clone(&finished);
		move || {
			if entered.send(()).is_ok() {
				let _ = lock(&left).recv_timeout(PATIENCE);
				finished.store(true, Ordering::SeqCst);
			}
		}
	});
	let callback = thread::spawn({
		let feed = Arc::clone(&feed);
		move || pour(&feed, 1)
	});
	inside.recv_timeout(PATIENCE).expect("callback started");
	let (closed, observed) = mpsc::channel();
	let closing = thread::spawn({
		let feed = Arc::clone(&feed);
		let finished = Arc::clone(&finished);
		move || {
			feed.close();
			let _ = closed.send(finished.load(Ordering::SeqCst));
		}
	});

	assert!(observed.recv_timeout(Duration::from_millis(100)).is_err());
	leave.send(()).expect("callback still waiting");

	assert_eq!(observed.recv_timeout(PATIENCE), Ok(true));
	assert!(callback.join().is_ok());
	assert!(closing.join().is_ok());
}

#[test]
fn a_device_that_waits_for_its_last_callback_can_still_be_closed() {
	let (_listener, feed) =
		listener(|| thread::sleep(Duration::from_millis(5)));
	struct Pouring {
		halt: Arc<AtomicBool>,
		callback: Option<thread::JoinHandle<()>>,
	}
	impl Drop for Pouring {
		fn drop(&mut self) {
			self.halt.store(true, Ordering::SeqCst);
			if let Some(callback) = self.callback.take() {
				callback.join().expect("callback");
			}
		}
	}
	let open = record(Arc::clone(&feed), (), |feed| {
		let halt = Arc::new(AtomicBool::new(false));
		let callback = thread::spawn({
			let feed = Arc::clone(feed);
			let halt = Arc::clone(&halt);
			move || {
				while !halt.load(Ordering::SeqCst) {
					pour(&feed, 1);
				}
			}
		});
		Ok(Pouring {
			halt,
			callback: Some(callback),
		})
	})
	.expect("open");
	let began = Instant::now();

	open.close();

	assert!(began.elapsed() < PATIENCE);
}

#[test]
fn a_failure_is_reported_once_and_releases_the_device_by_itself() {
	let (listener, feed) = listener(|| {});
	let (device, released) = device(Duration::ZERO);
	let open = open_with(&feed, device).expect("open");

	feed.fail(CaptureFailure::DeviceLost);
	feed.fail(CaptureFailure::Interrupted);

	assert_eq!(*lock(&listener.failures), [CaptureFailure::DeviceLost]);
	assert!(released.recv_timeout(PATIENCE).is_ok());
	open.close();
}

#[test]
fn audio_after_a_failure_is_wiped_and_never_handed_over() {
	let (listener, feed) = listener(|| {});

	feed.fail(CaptureFailure::Interrupted);

	assert!(!pour(&feed, 3));
	assert!(lock(&listener.received).is_empty());
}

#[test]
fn a_failure_while_opening_refuses_and_is_reported() {
	let (listener, feed) = listener(|| {});
	let (device, released) = device(Duration::ZERO);

	let refusal = record(feed, (), move |feed| {
		feed.fail(CaptureFailure::Hidden);
		Ok(device)
	})
	.err();

	assert_eq!(refusal, Some(OpenError::Hidden));
	assert_eq!(*lock(&listener.failures), [CaptureFailure::Hidden]);
	assert!(released.try_recv().is_ok());
}

#[test]
fn a_failure_before_opening_never_touches_the_device() {
	let (_listener, feed) = listener(|| {});
	let touched = Arc::new(AtomicBool::new(false));
	feed.fail(CaptureFailure::Hidden);

	let refusal = record(feed, (), {
		let touched = Arc::clone(&touched);
		move |_| {
			touched.store(true, Ordering::SeqCst);
			Ok(())
		}
	})
	.err();

	assert_eq!(refusal, Some(OpenError::Hidden));
	assert!(!touched.load(Ordering::SeqCst));
}

#[test]
fn a_receiver_that_wants_no_more_stops_the_device() {
	let (listener, feed) = listener(|| {});
	let (device, released) = device(Duration::ZERO);
	let open = open_with(&feed, device).expect("open");
	listener.wants.store(false, Ordering::SeqCst);

	assert!(!pour(&feed, 2));

	assert!(released.recv_timeout(PATIENCE).is_ok());
	assert!(lock(&listener.failures).is_empty());
	open.close();
}

#[test]
fn a_crashed_owner_thread_does_not_hold_up_closing() {
	let (_listener, feed) = listener(|| {});
	let began = Instant::now();
	let open = record(Arc::clone(&feed), (), |feed| -> Result<(), _> {
		pour(feed, 1);
		panic!("the owner thread crashed")
	});

	drop(open);

	assert!(feed.until_released(Duration::ZERO));
	assert!(began.elapsed() < PATIENCE);
}

fn held(turn: &Arc<()>) -> bool {
	Arc::strong_count(turn) > 1
}

fn feed_holding(turn: &Arc<()>) -> Arc<Feed> {
	let (listener, _) = listener(|| {});
	Feed::new(PcmSink::new(listener).holding(Arc::clone(turn)))
}

#[test]
fn a_stuck_device_keeps_the_only_microphone_taken_until_it_is_released() {
	struct Stuck(Receiver<()>);
	impl Drop for Stuck {
		fn drop(&mut self) {
			let _ = self.0.recv_timeout(PATIENCE);
		}
	}
	let turn = Arc::new(());
	let feed = feed_holding(&turn);
	let (unstick, stuck) = mpsc::channel();
	let open = record(Arc::clone(&feed), (), move |feed| {
		pour(feed, 1);
		Ok(Stuck(stuck))
	})
	.expect("open");

	feed.close();

	assert!(!feed.until_released(Duration::from_millis(100)));
	assert!(held(&turn));
	unstick.send(()).expect("the device is still stuck");
	assert!(feed.until_released(PATIENCE));
	assert!(!held(&turn));
	open.close();
}

#[test]
fn the_only_microphone_is_free_again_once_closing_returns() {
	let turn = Arc::new(());
	let feed = feed_holding(&turn);
	let (device, _released) = device(Duration::from_millis(50));
	let open = open_with(&feed, device).expect("open");
	assert!(held(&turn));

	open.close();

	assert!(!held(&turn));
}

#[test]
fn a_refused_opening_leaves_the_only_microphone_free() {
	let turn = Arc::new(());

	let refusal = record(feed_holding(&turn), (), |_| {
		Err::<Device, _>(OpenError::Busy)
	})
	.err();

	assert_eq!(refusal, Some(OpenError::Busy));
	assert!(!held(&turn));
}

#[test]
fn waiting_for_a_stuck_device_is_bounded() {
	let (_listener, feed) = listener(|| {});
	let _ownership = feed.own().expect("ownership");

	assert!(!feed.until_released(Duration::from_millis(50)));
}

#[test]
fn an_accepted_prompt_is_just_granted_and_a_refused_one_blocked() {
	for (granted, access) in
		[(true, Access::JustGranted), (false, Access::Blocked)]
	{
		let (completion, mut answer) = prompt();

		completion.call((Bool::new(granted),));
		completion.call((Bool::new(!granted),));

		assert_eq!(answer.try_recv(), Ok(granted));
		let (sender, answer) = oneshot::channel();
		sender.send(granted).expect("receiver");
		assert_eq!(answered(answer).now_or_never(), Some(access));
	}
}

#[test]
fn a_prompt_that_never_answers_is_blocked() {
	let (sender, answer) = oneshot::channel();
	drop(sender);

	assert_eq!(answered(answer).now_or_never(), Some(Access::Blocked));
}

trait NowOrNever: std::future::Future + Sized {
	fn now_or_never(self) -> Option<Self::Output> {
		let mut future = std::pin::pin!(self);
		let mut context =
			std::task::Context::from_waker(std::task::Waker::noop());
		match future.as_mut().poll(&mut context) {
			std::task::Poll::Ready(output) => Some(output),
			std::task::Poll::Pending => None,
		}
	}
}

impl<Task: std::future::Future> NowOrNever for Task {}

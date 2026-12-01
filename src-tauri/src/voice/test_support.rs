use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime};

use tokio::runtime::Handle;
use tokio::sync::{watch, Notify};
use tokio::time::Instant;
use zeroize::Zeroizing;

use super::capture::{
	Access, AccessRequest, CaptureFailure, Lease, Microphone, OpenError,
	OpenMicrophone, PcmSink, SAMPLE_RATE,
};
use super::encoding::Encoder;
use super::recorder::{StartRequest, Surroundings};
use super::supervisor::{MainThread, WallClock};
use super::{Standing, StartOutcome, VoiceEvent, VoiceRecorder};

pub(super) const PROFILE: &str = "42";
pub(super) const BUFFER: Duration = Duration::from_millis(100);
const GATE_PATIENCE: Duration = Duration::from_secs(5);
const SAMPLES_PER_BUFFER: usize = SAMPLE_RATE as usize / 10;

pub(super) fn signed_in(profile_id: &str) -> Option<grindr::Session> {
	Some(grindr::Session {
		credentials: grindr::Credentials {
			email: "user@example.com".to_owned(),
			profile_id: Some(profile_id.to_owned()),
			auth_token: "auth-token".to_owned(),
			kind: grindr::SessionKind::Email,
			third_party_user_id: None,
		},
		token: None,
	})
}

#[derive(Default)]
pub(super) struct Gate {
	closed: Mutex<bool>,
	opened: Condvar,
}

impl Gate {
	pub(super) fn close(&self) {
		*self.closed.lock().expect("gate") = true;
	}

	pub(super) fn open(&self) {
		*self.closed.lock().expect("gate") = false;
		self.opened.notify_all();
	}

	pub(super) fn is_open(&self) -> bool {
		!*self.closed.lock().expect("gate")
	}

	pub(super) fn pass(&self) {
		let closed = self.closed.lock().expect("gate");
		drop(
			self.opened
				.wait_timeout_while(closed, GATE_PATIENCE, |closed| *closed)
				.expect("gate"),
		);
	}
}

#[derive(Default)]
pub(super) struct Audio {
	pub pushed: AtomicUsize,
	pub wiped: AtomicUsize,
	pub panics: AtomicBool,
	pub encoding: AtomicBool,
	pub push_gate: Gate,
}

pub(super) struct FakeEncoder(pub Arc<Audio>);

impl Encoder for FakeEncoder {
	fn push(&mut self, pcm: &[i16]) {
		self.0.encoding.store(true, Ordering::SeqCst);
		self.0.push_gate.pass();
		assert!(!self.0.panics.load(Ordering::SeqCst), "encoder bug");
		self.0.pushed.fetch_add(pcm.len(), Ordering::SeqCst);
	}

	fn finish(self: Box<Self>) -> Zeroizing<Vec<u8>> {
		self.0.encoding.store(true, Ordering::SeqCst);
		self.0.push_gate.pass();
		assert!(!self.0.panics.load(Ordering::SeqCst), "encoder bug");
		Zeroizing::new(vec![7; 3])
	}
}

impl Drop for FakeEncoder {
	fn drop(&mut self) {
		self.0.wiped.fetch_add(1, Ordering::SeqCst);
	}
}

#[derive(Default)]
pub(super) struct Closes {
	pub count: AtomicUsize,
	pub gate: Gate,
	pub give_up: AtomicBool,
	pub still_running: Mutex<Vec<Lease>>,
}

pub(super) struct FakeOpenMicrophone {
	closes: Arc<Closes>,
	lease: Lease,
}

impl OpenMicrophone for FakeOpenMicrophone {
	fn close(self: Box<Self>) {
		let Self { closes, lease } = *self;
		closes.gate.pass();
		if closes.give_up.load(Ordering::SeqCst) {
			closes.still_running.lock().expect("leases").push(lease);
		}
		closes.count.fetch_add(1, Ordering::SeqCst);
	}
}

pub(super) struct FakeMicrophone {
	pub access: Mutex<Result<Access, OpenError>>,
	pub prompt: Option<Arc<Notify>>,
	pub refusal: Mutex<Option<OpenError>>,
	pub opens: AtomicUsize,
	pub open_gate: Gate,
	pub closes: Arc<Closes>,
	pub sink: Mutex<Option<PcmSink>>,
}

impl Default for FakeMicrophone {
	fn default() -> Self {
		Self {
			access: Mutex::new(Ok(Access::Granted)),
			prompt: None,
			refusal: Mutex::default(),
			opens: AtomicUsize::default(),
			open_gate: Gate::default(),
			closes: Arc::default(),
			sink: Mutex::default(),
		}
	}
}

impl Microphone for FakeMicrophone {
	fn request_access(&self) -> AccessRequest<'_> {
		Box::pin(async move {
			if let Some(prompt) = &self.prompt {
				prompt.notified().await;
			}
			self.access.lock().expect("access").clone()
		})
	}

	fn open(
		&self,
		sink: PcmSink,
	) -> Result<Box<dyn OpenMicrophone>, OpenError> {
		self.opens.fetch_add(1, Ordering::SeqCst);
		*self.sink.lock().expect("sink") = Some(sink.without_lease());
		self.open_gate.pass();
		match self.refusal.lock().expect("refusal").clone() {
			Some(refusal) => Err(refusal),
			None => Ok(Box::new(FakeOpenMicrophone {
				closes: self.closes.clone(),
				lease: sink.lease(),
			})),
		}
	}
}

#[derive(Default)]
pub(super) struct FakeMainThread {
	blocked: AtomicBool,
	asked: AtomicUsize,
	waiting: Mutex<Vec<Arc<AtomicBool>>>,
}

impl FakeMainThread {
	pub(super) fn block(&self) {
		self.blocked.store(true, Ordering::SeqCst);
	}

	pub(super) fn asked(&self) -> usize {
		self.asked.load(Ordering::SeqCst)
	}

	pub(super) fn unanswered(&self) -> usize {
		self.waiting.lock().expect("waiting").len()
	}

	pub(super) fn unblock(&self) {
		self.blocked.store(false, Ordering::SeqCst);
		for alive in self.waiting.lock().expect("waiting").drain(..) {
			alive.store(true, Ordering::SeqCst);
		}
	}
}

impl MainThread for FakeMainThread {
	fn prove_alive(&self, alive: Arc<AtomicBool>) {
		self.asked.fetch_add(1, Ordering::SeqCst);
		if self.blocked.load(Ordering::SeqCst) {
			self.waiting.lock().expect("waiting").push(alive);
		} else {
			alive.store(true, Ordering::SeqCst);
		}
	}
}

pub(super) struct FakeWallClock {
	started: Instant,
	asleep: Mutex<Duration>,
}

impl FakeWallClock {
	pub(super) fn sleep_through(&self, time: Duration) {
		*self.asleep.lock().expect("asleep") += time;
	}
}

impl WallClock for FakeWallClock {
	fn now(&self) -> SystemTime {
		SystemTime::UNIX_EPOCH
			+ self.started.elapsed()
			+ *self.asleep.lock().expect("asleep")
	}
}

pub(crate) struct Rig {
	pub(crate) recorder: VoiceRecorder,
	pub(super) microphone: Arc<FakeMicrophone>,
	pub(super) main_thread: Arc<FakeMainThread>,
	pub(super) wall_clock: Arc<FakeWallClock>,
	pub(super) audio: Arc<Audio>,
	pub(super) sessions: watch::Sender<Option<grindr::Session>>,
	pub(super) events: Arc<Mutex<Vec<VoiceEvent>>>,
	said: Arc<Mutex<Vec<VoiceEvent>>>,
	closes_at_limit: Arc<AtomicUsize>,
}

impl Rig {
	pub(crate) fn new() -> Self {
		Self::with(FakeMicrophone::default())
	}

	pub(super) fn with(microphone: FakeMicrophone) -> Self {
		let microphone = Arc::new(microphone);
		let main_thread = Arc::new(FakeMainThread::default());
		let wall_clock = Arc::new(FakeWallClock {
			started: Instant::now(),
			asleep: Mutex::default(),
		});
		let audio = Arc::new(Audio::default());
		let encoded = audio.clone();
		Self {
			recorder: VoiceRecorder::new(Surroundings {
				microphone: microphone.clone(),
				main_thread: main_thread.clone(),
				wall_clock: wall_clock.clone(),
				new_encoder: Arc::new(move || {
					Box::new(FakeEncoder(encoded.clone()))
				}),
				runtime: Handle::current(),
			}),
			microphone,
			main_thread,
			wall_clock,
			audio,
			sessions: watch::channel(signed_in(PROFILE)).0,
			events: Arc::default(),
			said: Arc::default(),
			closes_at_limit: Arc::default(),
		}
	}

	pub(super) fn request(&self, attempt: &str) -> StartRequest {
		let events = self.events.clone();
		let said = self.said.clone();
		let closes = self.microphone.closes.clone();
		let closes_at_limit = self.closes_at_limit.clone();
		StartRequest {
			attempt: attempt.to_owned(),
			sessions: self.sessions.subscribe(),
			events: Arc::new(move |event| {
				said.lock().expect("said").push(event);
				if event == VoiceEvent::Limit {
					let closed = closes.count.load(Ordering::SeqCst);
					closes_at_limit.store(closed, Ordering::SeqCst);
				}
				if !matches!(event, VoiceEvent::Level { .. }) {
					events.lock().expect("events").push(event);
				}
			}),
		}
	}

	pub(super) async fn start(&self, attempt: &str) -> StartOutcome {
		self.recorder.expect(attempt);
		self.recorder.start(self.request(attempt)).await
	}

	pub(super) fn start_in_background(
		&self,
		attempt: &str,
	) -> tokio::task::JoinHandle<StartOutcome> {
		let recorder = self.recorder.clone();
		recorder.expect(attempt);
		let request = self.request(attempt);
		tokio::spawn(async move { recorder.start(request).await })
	}

	pub(super) fn begin(&self, attempt: &str) -> bool {
		self.recorder.begin(attempt) && self.say()
	}

	pub(crate) async fn record(&self, attempt: &str) {
		assert_eq!(self.start(attempt).await, StartOutcome::Ready);
		assert!(self.begin(attempt));
		self.keep_talking();
	}

	pub(super) fn sink(&self) -> PcmSink {
		let sink = self.microphone.sink.lock().expect("sink").clone();
		sink.expect("the mic was opened")
	}

	pub(crate) fn say(&self) -> bool {
		self.sink().hand_over(&mut [1; SAMPLES_PER_BUFFER])
	}

	pub(super) fn keep_talking(&self) {
		let sink = self.sink();
		tokio::spawn(async move {
			while sink.hand_over(&mut [1; SAMPLES_PER_BUFFER]) {
				tokio::time::sleep(BUFFER).await;
			}
		});
	}

	pub(super) fn fail(&self, failure: CaptureFailure) {
		self.sink().fail(failure);
	}

	pub(super) async fn pong_for(&self, attempt: &str, time: Duration) {
		let until = Instant::now() + time;
		while Instant::now() < until {
			assert_ne!(
				self.recorder.pong(attempt, true),
				Standing::Over,
				"ended early: {:?}",
				self.events()
			);
			tokio::time::sleep(Duration::from_secs(1)).await;
		}
	}

	pub(super) fn events(&self) -> Vec<VoiceEvent> {
		self.events.lock().expect("events").clone()
	}

	pub(super) fn closes_at_limit(&self) -> usize {
		self.closes_at_limit.load(Ordering::SeqCst)
	}

	pub(super) fn said(&self) -> Vec<VoiceEvent> {
		self.said.lock().expect("said").clone()
	}

	pub(super) fn levels(&self) -> Vec<u16> {
		self.said()
			.into_iter()
			.filter_map(|event| match event {
				VoiceEvent::Level { rms } => Some(rms),
				_ => None,
			})
			.collect()
	}

	pub(super) fn say_at(&self, loudness: i16) -> bool {
		self.sink().hand_over(&mut [loudness; SAMPLES_PER_BUFFER])
	}

	pub(crate) fn closing_words(&self) -> Vec<VoiceEvent> {
		self.events()
			.into_iter()
			.filter(|event| matches!(event, VoiceEvent::Ended { .. }))
			.collect()
	}

	pub(super) fn pings(&self) -> usize {
		self.events()
			.into_iter()
			.filter(|event| matches!(event, VoiceEvent::Ping))
			.count()
	}

	pub(super) fn closes(&self) -> usize {
		self.microphone.closes.count.load(Ordering::SeqCst)
	}

	pub(super) fn opens(&self) -> usize {
		self.microphone.opens.load(Ordering::SeqCst)
	}

	pub(crate) fn wiped(&self) -> usize {
		self.audio.wiped.load(Ordering::SeqCst)
	}

	pub(super) fn kept_samples(&self) -> usize {
		self.audio.pushed.load(Ordering::SeqCst)
	}

	pub(super) async fn settle(&self) {
		tokio::time::sleep(Duration::from_millis(1)).await;
	}

	pub(super) async fn until_opening(&self) {
		while self.opens() == 0 {
			tokio::task::yield_now().await;
			std::thread::sleep(Duration::from_millis(1));
		}
	}
}

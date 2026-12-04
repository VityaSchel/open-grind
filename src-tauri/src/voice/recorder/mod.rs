use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::{watch, Notify, Semaphore};
use tokio::time::timeout;
use zeroize::Zeroizing;

use super::capture::{Access, Microphone, OpenError, PcmSink};
use super::encoding::Encoder;
use super::session::{Ending, Sealed, Session, SessionParts, Stage};
use super::supervisor::{supervise, MainThread, Supervision, WallClock};
use super::{EndReason, Events, Finished, Refusal, Standing, StartOutcome};
use crate::upload::file::{profile_of, signed_in_as};

pub(super) const TURN_PATIENCE: Duration = Duration::from_secs(3);
pub(super) const UNSENT_LIFETIME: Duration = Duration::from_secs(60);
pub(super) const REMEMBERED_ATTEMPTS: usize = 64;

pub(super) struct Surroundings {
	pub microphone: Arc<dyn Microphone>,
	pub main_thread: Arc<dyn MainThread>,
	pub wall_clock: Arc<dyn WallClock>,
	pub new_encoder: Arc<dyn Fn() -> Box<dyn Encoder> + Send + Sync>,
	pub runtime: Handle,
}

pub(super) struct StartRequest {
	pub attempt: String,
	pub sessions: watch::Receiver<Option<grindr::Session>>,
	pub events: Events,
}

#[derive(Clone)]
pub(super) struct Recording {
	pub attempt: String,
	pub profile_id: String,
	pub duration_ms: u64,
	pub bytes: Arc<Zeroizing<Vec<u8>>>,
	tried: bool,
}

struct Attempt {
	id: String,
	outcome: watch::Receiver<Option<StartOutcome>>,
}

struct Upload {
	attempt: String,
	aborted: Arc<Notify>,
}

#[derive(Default)]
struct Desk {
	current: Option<Arc<Session>>,
	finishing: Option<Arc<Session>>,
	expected: VecDeque<String>,
	attempts: VecDeque<Attempt>,
	recordings: Vec<Recording>,
	uploads: Vec<Upload>,
}

impl Desk {
	fn outcome_of(
		&self,
		attempt: &str,
	) -> Option<watch::Receiver<Option<StartOutcome>>> {
		self.attempts
			.iter()
			.find(|known| known.id == attempt)
			.map(|known| known.outcome.clone())
	}

	fn remember(
		&mut self,
		attempt: &str,
		outcome: watch::Receiver<Option<StartOutcome>>,
	) {
		if self.attempts.len() >= REMEMBERED_ATTEMPTS {
			self.attempts.pop_front();
		}
		self.attempts.push_back(Attempt {
			id: attempt.to_owned(),
			outcome,
		});
	}

	fn expect(&mut self, attempt: &str) {
		if self.expected.len() >= REMEMBERED_ATTEMPTS {
			self.expected.pop_front();
		}
		self.expected.push_back(attempt.to_owned());
	}

	fn was_expecting(&mut self, attempt: &str) -> bool {
		let expecting = self.expected.len();
		self.expected.retain(|expected| expected != attempt);
		self.expected.len() < expecting
	}

	fn keep_alive(&self, request: &StartRequest) {
		let sessions = [&self.current, &self.finishing].into_iter().flatten();
		for session in sessions {
			if session.attempt() == request.attempt {
				session.keep_alive(request.events.clone());
			}
		}
	}

	fn session(&self, attempt: &str) -> Option<Arc<Session>> {
		self.current
			.as_ref()
			.filter(|session| session.attempt() == attempt)
			.cloned()
	}

	fn is_current(&self, session: &Arc<Session>) -> bool {
		self.current
			.as_ref()
			.is_some_and(|current| Arc::ptr_eq(current, session))
	}

	fn forget(&mut self, session: &Arc<Session>) {
		if self.is_current(session) {
			self.current = None;
		}
	}

	fn stop_finishing(&mut self, session: &Arc<Session>) -> bool {
		let finishing = self
			.finishing
			.take_if(|finishing| Arc::ptr_eq(finishing, session));
		finishing.is_some_and(|finishing| finishing.finished())
	}

	fn end_capture(&mut self, reason: EndReason) {
		self.current.take_if(|session| session.end_capture(reason));
	}

	fn end_sessions(
		&mut self,
		ending: Ending,
		ends: impl Fn(&Session) -> bool,
	) {
		for slot in [&mut self.current, &mut self.finishing] {
			if let Some(session) = slot.take_if(|session| ends(session)) {
				session.end(ending);
			}
		}
	}

	fn take_recording(&mut self, attempt: &str) -> Option<Recording> {
		let at = self
			.recordings
			.iter()
			.position(|recording| recording.attempt == attempt)?;
		Some(self.recordings.swap_remove(at))
	}

	fn was_tried(&self, attempt: &str) -> bool {
		self.recordings
			.iter()
			.any(|recording| recording.attempt == attempt && recording.tried)
	}

	fn is_uploading(&self, attempt: &str) -> bool {
		self.uploads.iter().any(|upload| upload.attempt == attempt)
	}

	fn abort_uploads(&mut self, aborts: impl Fn(&Upload) -> bool) {
		self.uploads.retain(|upload| {
			let abort = aborts(upload);
			if abort {
				upload.aborted.notify_one();
			}
			!abort
		});
	}
}

struct Shared {
	surroundings: Surroundings,
	turn: Arc<Semaphore>,
	finishing: tokio::sync::Mutex<()>,
	desk: Mutex<Desk>,
}

impl Shared {
	fn desk(&self) -> MutexGuard<'_, Desk> {
		self.desk.lock().unwrap_or_else(PoisonError::into_inner)
	}
}

struct EndOnDrop(Option<Arc<Session>>);

impl EndOnDrop {
	fn disarm(mut self) {
		self.0 = None;
	}
}

impl Drop for EndOnDrop {
	fn drop(&mut self) {
		if let Some(session) = &self.0 {
			session.end(Ending::Canceled);
		}
	}
}

enum Admission {
	Repeated(watch::Receiver<Option<StartOutcome>>),
	Refused(Refusal),
	New {
		session: Arc<Session>,
		outcome: watch::Sender<Option<StartOutcome>>,
	},
}

pub(super) struct Claim {
	pub recording: Recording,
	pub ticket: UploadTicket,
}

pub(super) struct UploadTicket {
	shared: Arc<Shared>,
	aborted: Arc<Notify>,
}

impl UploadTicket {
	pub(super) async fn aborted(&self) {
		self.aborted.notified().await;
	}
}

impl Drop for UploadTicket {
	fn drop(&mut self) {
		self.shared
			.desk()
			.uploads
			.retain(|upload| !Arc::ptr_eq(&upload.aborted, &self.aborted));
	}
}

#[derive(Clone)]
pub(crate) struct VoiceRecorder(Arc<Shared>);

impl VoiceRecorder {
	pub(super) fn new(surroundings: Surroundings) -> Self {
		Self(Arc::new(Shared {
			surroundings,
			turn: Arc::new(Semaphore::new(1)),
			finishing: tokio::sync::Mutex::new(()),
			desk: Mutex::default(),
		}))
	}

	pub(crate) fn end_all(&self, reason: EndReason) {
		let mut desk = self.0.desk();
		desk.expected.clear();
		if reason.ends_only_recording() {
			desk.end_capture(reason);
		} else {
			desk.end_sessions(Ending::Stopped(reason), |_| true);
			desk.recordings.clear();
			desk.abort_uploads(|_| true);
		}
	}

	pub(super) fn expect(&self, attempt: &str) {
		self.0.desk().expect(attempt);
	}

	#[cfg(test)]
	pub(super) fn expects(&self, attempt: &str) -> bool {
		self.0.desk().expected.iter().any(|known| known == attempt)
	}

	pub(super) async fn start(&self, request: StartRequest) -> StartOutcome {
		match self.admit(&request) {
			Admission::Refused(reason) => reason.into(),
			Admission::Repeated(outcome) => {
				self.repeat(&request.attempt, outcome).await
			}
			Admission::New { session, outcome } => {
				let guard = EndOnDrop(Some(session.clone()));
				let opened = match self.open(&session).await {
					Ok(()) => self.announce(&session, request),
					Err(reason) => Err(reason),
				};
				let answer = match opened {
					Ok(()) => {
						guard.disarm();
						StartOutcome::Ready
					}
					Err(reason) => {
						self.0.desk().forget(&session);
						drop(guard);
						reason.into()
					}
				};
				outcome.send_replace(Some(answer));
				answer
			}
		}
	}

	fn admit(&self, request: &StartRequest) -> Admission {
		let surroundings = &self.0.surroundings;
		let mut desk = self.0.desk();
		let expected = desk.was_expecting(&request.attempt);
		if let Some(outcome) = desk.outcome_of(&request.attempt) {
			desk.keep_alive(request);
			return Admission::Repeated(outcome);
		}
		if !expected {
			return Admission::Refused(Refusal::Canceled);
		}
		let profile_id =
			profile_of(&request.sessions.borrow()).map(str::to_owned);
		let Some(profile_id) = profile_id else {
			return Admission::Refused(Refusal::SignedOut);
		};
		let (outcome, known) = watch::channel(None);
		desk.remember(&request.attempt, known);
		let session = Arc::new(Session::new(SessionParts {
			attempt: request.attempt.clone(),
			profile_id,
			sessions: request.sessions.clone(),
			encoder: (surroundings.new_encoder)(),
			runtime: surroundings.runtime.clone(),
		}));
		if let Some(replaced) = desk.current.replace(session.clone()) {
			replaced.end(Ending::Stopped(EndReason::Closed));
		}
		Admission::New { session, outcome }
	}

	async fn repeat(
		&self,
		attempt: &str,
		mut outcome: watch::Receiver<Option<StartOutcome>>,
	) -> StartOutcome {
		let first = match outcome.wait_for(Option::is_some).await {
			Ok(known) => *known,
			Err(_) => None,
		};
		match first {
			Some(StartOutcome::Ready)
				if self.0.desk().session(attempt).is_none() =>
			{
				Refusal::Canceled.into()
			}
			Some(outcome) => outcome,
			None => Refusal::Canceled.into(),
		}
	}

	async fn open(&self, session: &Arc<Session>) -> Result<(), Refusal> {
		let surroundings = &self.0.surroundings;
		match surroundings.microphone.request_access().await {
			Ok(Access::Granted) => {}
			Ok(Access::JustGranted) => return Err(Refusal::PermissionGranted),
			Ok(Access::Declined) => return Err(Refusal::PermissionDeclined),
			Ok(Access::Blocked) => return Err(Refusal::PermissionBlocked),
			Err(error) => return Err(error.into()),
		}

		let turn = tokio::select! {
			biased;
			over = over_or_signed_out(session) => {
				return Err(refusal_after(over));
			}
			turn = timeout(
				TURN_PATIENCE,
				self.0.turn.clone().acquire_owned(),
			) => turn,
		};
		let Ok(Ok(turn)) = turn else {
			return Err(Refusal::Busy);
		};

		let opening = {
			let session = session.clone();
			let microphone = surroundings.microphone.clone();
			let sink = PcmSink::new(session.clone()).holding(turn);
			surroundings.runtime.spawn_blocking(move || {
				if !sink.wanted() {
					return Err(Refusal::Canceled);
				}
				session.attach(microphone.open(sink)?);
				Ok(())
			})
		};
		tokio::select! {
			biased;
			over = over_or_signed_out(session) => Err(refusal_after(over)),
			opened = opening => match opened {
				Ok(Ok(())) => Ok(()),
				Ok(Err(refusal)) => Err(refusal),
				Err(_) => Err(Refusal::Failed),
			},
		}
	}

	fn announce(
		&self,
		session: &Arc<Session>,
		request: StartRequest,
	) -> Result<(), Refusal> {
		{
			let desk = self.0.desk();
			if !signed_in_as(&request.sessions.borrow(), session.profile_id()) {
				return Err(Refusal::SignedOut);
			}
			if !session.ready() {
				return Err(refusal_after(session.stage()));
			}
			if !desk.is_current(session) {
				return Err(Refusal::Canceled);
			}
		}
		let surroundings = &self.0.surroundings;
		let supervision = supervise(Supervision {
			session: session.clone(),
			events: request.events,
			main_thread: surroundings.main_thread.clone(),
			wall_clock: surroundings.wall_clock.clone(),
			sessions: request.sessions,
		});
		let shared = self.0.clone();
		let session = session.clone();
		surroundings.runtime.spawn(async move {
			supervision.await;
			shared.desk().forget(&session);
		});
		Ok(())
	}

	pub(super) fn begin(&self, attempt: &str) -> bool {
		let session = self.0.desk().session(attempt);
		session.is_some_and(|session| session.begin())
	}

	pub(super) fn pong(&self, attempt: &str, showing: bool) -> Standing {
		let Some(session) = self.0.desk().session(attempt) else {
			return Standing::Over;
		};
		if !showing {
			session.hide();
			return Standing::Over;
		}
		session.page_answered();
		match session.stage() {
			Stage::Opening | Stage::Ready | Stage::Live => Standing::Recording,
			Stage::Full => Standing::Full,
			Stage::Finishing | Stage::Finished | Stage::Ended(_) => {
				Standing::Over
			}
		}
	}

	pub(super) fn cancel(&self, attempt: &str) {
		let mut desk = self.0.desk();
		desk.end_sessions(Ending::Canceled, |session| {
			session.attempt() == attempt
		});
		drop(desk.take_recording(attempt));
		desk.abort_uploads(|upload| upload.attempt == attempt);
		if desk.outcome_of(attempt).is_none() {
			let (_, canceled) = watch::channel(Some(Refusal::Canceled.into()));
			desk.remember(attempt, canceled);
		}
	}

	pub(super) fn delivered(&self, attempt: &str) {
		drop(self.0.desk().take_recording(attempt));
	}

	pub(super) fn cancel_everything(&self) {
		let mut desk = self.0.desk();
		desk.expected.clear();
		desk.end_sessions(Ending::Canceled, |_| true);
		desk.recordings.clear();
		desk.abort_uploads(|_| true);
	}

	pub(super) async fn finish(&self, attempt: &str) -> Option<Finished> {
		let shared = &self.0;
		let _one_at_a_time = shared.finishing.lock().await;
		let session = {
			let mut desk = shared.desk();
			if let Some(recording) = desk
				.recordings
				.iter()
				.find(|recording| recording.attempt == attempt)
			{
				return Some(Finished {
					duration_ms: recording.duration_ms,
				});
			}
			let session = desk.session(attempt)?;
			desk.forget(&session);
			if !session.stop() {
				let was_waiting_for_begin = session.end(Ending::Canceled);
				return was_waiting_for_begin
					.then_some(Finished { duration_ms: 0 });
			}
			desk.finishing = Some(session.clone());
			session
		};
		session.release();
		let sealed = session.flush();
		self.store(&session, sealed)
	}

	fn store(
		&self,
		session: &Arc<Session>,
		sealed: Option<Sealed>,
	) -> Option<Finished> {
		let mut desk = self.0.desk();
		let stored = desk.stop_finishing(session);
		let sealed = sealed.filter(|_| stored)?;
		let attempt = session.attempt().to_owned();
		desk.recordings.push(Recording {
			attempt: attempt.clone(),
			profile_id: session.profile_id().to_owned(),
			duration_ms: sealed.duration_ms,
			bytes: Arc::new(sealed.bytes),
			tried: false,
		});
		drop(desk);

		let shared = self.0.clone();
		let session = session.clone();
		self.0.surroundings.runtime.spawn(async move {
			let mut sessions = session.sessions();
			let signed_out = sessions.wait_for(|current| {
				!signed_in_as(current, session.profile_id())
			});
			tokio::pin!(signed_out);
			let expired = tokio::select! {
				() = tokio::time::sleep(UNSENT_LIFETIME) => true,
				_ = &mut signed_out => false,
			};
			if expired && shared.desk().was_tried(&attempt) {
				let _ = signed_out.await;
			}
			drop(shared.desk().take_recording(&attempt));
		});
		Some(Finished {
			duration_ms: sealed.duration_ms,
		})
	}

	pub(super) fn claim(&self, attempt: &str) -> Option<Claim> {
		let mut desk = self.0.desk();
		if desk.is_uploading(attempt) {
			return None;
		}
		let kept = desk
			.recordings
			.iter_mut()
			.find(|recording| recording.attempt == attempt)?;
		kept.tried = true;
		let recording = kept.clone();
		let aborted = Arc::new(Notify::new());
		desk.uploads.push(Upload {
			attempt: attempt.to_owned(),
			aborted: aborted.clone(),
		});
		Some(Claim {
			recording,
			ticket: UploadTicket {
				shared: self.0.clone(),
				aborted,
			},
		})
	}
}

impl EndReason {
	fn ends_only_recording(self) -> bool {
		match self {
			EndReason::SignedOut | EndReason::Closed => false,
			EndReason::Hidden
			| EndReason::DeviceLost
			| EndReason::Interrupted
			| EndReason::Silenced
			| EndReason::Unresponsive
			| EndReason::Failed => true,
		}
	}
}

async fn over_or_signed_out(session: &Session) -> Stage {
	let mut sessions = session.sessions();
	tokio::select! {
		biased;
		over = session.over() => over,
		_ = sessions.wait_for(|current| {
			!signed_in_as(current, session.profile_id())
		}) => {
			session.end(Ending::Stopped(EndReason::SignedOut));
			session.stage()
		}
	}
}

fn refusal_after(stage: Stage) -> Refusal {
	let Stage::Ended(Ending::Stopped(reason)) = stage else {
		return Refusal::Canceled;
	};
	match reason {
		EndReason::Interrupted => Refusal::Busy,
		EndReason::Silenced => Refusal::Muted,
		EndReason::Hidden => Refusal::Hidden,
		EndReason::SignedOut => Refusal::SignedOut,
		EndReason::Closed => Refusal::Canceled,
		EndReason::DeviceLost => Refusal::NoMicrophone,
		EndReason::Unresponsive | EndReason::Failed => Refusal::Failed,
	}
}

impl From<OpenError> for Refusal {
	fn from(error: OpenError) -> Self {
		match error {
			OpenError::NoMicrophone => Refusal::NoMicrophone,
			OpenError::Blocked => Refusal::PermissionBlocked,
			OpenError::Muted => Refusal::Muted,
			OpenError::Busy => Refusal::Busy,
			OpenError::Hidden => Refusal::Hidden,
			OpenError::Failed(detail) => {
				tracing::warn!("[voice] could not open the mic: {detail}");
				Refusal::Failed
			}
		}
	}
}

#[cfg(test)]
mod tests;

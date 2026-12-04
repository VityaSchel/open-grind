use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Notify;
use tokio::time::sleep;

use super::*;
use crate::voice::capture::{AccessRequest, CaptureFailure, OpenMicrophone};
use crate::voice::session::MAX_SAMPLES;
use crate::voice::supervisor::{
	BEGIN_DEADLINE, LEVEL_EVERY, NO_PCM, PAGE_CEILING, PAGE_DEADLINE,
	PING_EVERY, TICK,
};
use crate::voice::test_support::{
	signed_in, Audio, FakeEncoder, FakeMicrophone, Gate, Rig, BUFFER, PROFILE,
};
use crate::voice::{Standing, VoiceEvent};

const A: &str = "attempt-a";
const B: &str = "attempt-b";

fn refused(reason: Refusal) -> StartOutcome {
	StartOutcome::Refused { reason }
}

fn ended(reason: EndReason) -> Vec<VoiceEvent> {
	vec![VoiceEvent::Ended { reason }]
}

fn assert_nothing_is_kept(rig: &Rig) {
	assert!(!rig.say(), "the session still listens");
	assert_eq!(rig.wiped(), 1, "the audio was not wiped");
	assert_eq!(rig.closes(), 1, "the mic was not closed exactly once");
	assert_eq!(rig.opens(), 1);
	assert!(rig.recorder.claim(A).is_none());
	assert_eq!(rig.recorder.pong(A, true), Standing::Over);
	assert!(!rig.recorder.begin(A));
}

async fn assert_ended(rig: &Rig, reason: EndReason) {
	sleep(2 * TICK).await;
	assert_nothing_is_kept(rig);
	assert_eq!(rig.closing_words(), ended(reason));
	assert!(rig.recorder.finish(A).await.is_none());
	sleep(Duration::from_secs(120)).await;
	assert_eq!(rig.closing_words(), ended(reason));
	assert_eq!(rig.closes(), 1);
}

#[tokio::test(start_paused = true)]
async fn samples_are_kept_from_begin_until_finish() {
	let rig = Rig::new();
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	assert!(rig.say());
	assert_eq!(rig.kept_samples(), 0);

	assert!(rig.begin(A));
	for _ in 0..7 {
		assert!(rig.say());
	}
	let finished = rig.recorder.finish(A).await;

	assert_eq!(rig.kept_samples(), 7 * 1600);
	assert_eq!(finished, Some(Finished { duration_ms: 700 }));
	assert!(!rig.say());
	assert_eq!(rig.kept_samples(), 7 * 1600);
	rig.settle().await;
	assert_eq!(rig.closes(), 1);
	let claim = rig.recorder.claim(A).expect("encoded bytes");
	assert_eq!(claim.recording.bytes.as_slice(), [7; 3]);
	assert_eq!(claim.recording.profile_id, PROFILE);
	assert_eq!(claim.recording.duration_ms, 700);
}

#[tokio::test(start_paused = true)]
async fn the_buffer_that_was_being_filled_at_begin_is_dropped() {
	let rig = Rig::new();
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	assert!(rig.recorder.begin(A));

	assert!(rig.say());
	assert_eq!(rig.kept_samples(), 0);
	assert!(rig.say());
	assert!(rig.recorder.begin(A));
	assert!(rig.say());

	assert_eq!(rig.kept_samples(), 2 * 1600);
	assert_eq!(
		rig.recorder.finish(A).await,
		Some(Finished { duration_ms: 200 })
	);
}

#[tokio::test(start_paused = true)]
async fn a_buffer_without_audio_is_not_the_one_dropped_at_begin() {
	let rig = Rig::new();
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	assert!(rig.recorder.begin(A));

	assert!(rig.sink().hand_over(&mut []));
	assert!(rig.say());

	assert_eq!(rig.kept_samples(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_message_released_at_once_is_empty_but_not_lost() {
	let rig = Rig::new();
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	assert!(rig.begin(A));

	assert_eq!(
		rig.recorder.finish(A).await,
		Some(Finished { duration_ms: 0 })
	);
	rig.settle().await;

	assert!(!rig.say());
	assert_eq!(rig.closes(), 1);
	assert_eq!(rig.wiped(), 1);
	assert_eq!(rig.events(), []);
}

#[tokio::test(start_paused = true)]
async fn a_message_released_before_it_began_is_empty_but_not_lost() {
	let rig = Rig::new();
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	assert!(rig.say());

	assert_eq!(
		rig.recorder.finish(A).await,
		Some(Finished { duration_ms: 0 })
	);
	rig.settle().await;

	assert_nothing_is_kept(&rig);
	assert_eq!(rig.events(), []);
	assert_eq!(rig.recorder.finish(A).await, None);
}

#[tokio::test(start_paused = true)]
async fn finishing_twice_reports_the_same_recording() {
	let rig = Rig::new();
	rig.record(A).await;
	sleep(Duration::from_millis(250)).await;

	let (first, second) =
		tokio::join!(rig.recorder.finish(A), rig.recorder.finish(A));

	assert_eq!(first, Some(Finished { duration_ms: 300 }));
	assert_eq!(second, first);
	rig.settle().await;
	assert_eq!(rig.closes(), 1);
}

#[tokio::test(start_paused = true)]
async fn finishing_again_while_the_last_audio_is_encoded_reports_the_same() {
	let rig = Arc::new(Rig::new());
	let again = Arc::new(std::sync::Mutex::new(None));
	let reported = again.clone();

	let finished = finish_while_encoding(&rig, move |rig| {
		let runtime = tokio::runtime::Builder::new_current_thread()
			.build()
			.expect("runtime");
		let second = runtime.block_on(rig.recorder.finish(A));
		*reported.lock().unwrap() = second;
	})
	.await;

	assert_eq!(finished, Some(Finished { duration_ms: 100 }));
	assert_eq!(*again.lock().unwrap(), finished);
}

#[tokio::test(start_paused = true)]
async fn a_recording_is_handed_over_while_the_mic_is_still_closing() {
	let rig = Rig::new();
	rig.record(A).await;
	rig.settle().await;
	rig.microphone.closes.gate.close();
	let released_at = tokio::time::Instant::now();

	let finished = rig.recorder.finish(A).await;

	assert_eq!(finished, Some(Finished { duration_ms: 100 }));
	assert_eq!(released_at.elapsed(), Duration::ZERO);
	assert_eq!(rig.closes(), 0);
	assert!(!rig.say(), "samples are still kept while the mic closes");
	rig.microphone.closes.gate.open();
	rig.settle().await;
	assert_eq!(rig.closes(), 1);
	assert!(rig.recorder.claim(A).is_some());
}

async fn finish_while_encoding(
	rig: &Arc<Rig>,
	act: impl Fn(&Rig) + Send + 'static,
) -> Option<Finished> {
	fn wait_until(condition: impl Fn() -> bool) {
		let asked_at = std::time::Instant::now();
		let patience = Duration::from_millis(500);
		while !condition() && asked_at.elapsed() < patience {
			std::thread::sleep(Duration::from_millis(1));
		}
	}

	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	assert!(rig.begin(A));
	assert!(rig.say());
	rig.audio.encoding.store(false, Ordering::SeqCst);
	rig.audio.push_gate.close();
	let acting = std::thread::spawn({
		let rig = rig.clone();
		move || {
			wait_until(|| rig.audio.encoding.load(Ordering::SeqCst));
			let acting = std::thread::spawn({
				let rig = rig.clone();
				move || act(&rig)
			});
			wait_until(|| {
				acting.is_finished()
					|| rig.recorder.0.desk.try_lock().map_or(true, |desk| {
						desk.finishing
							.as_ref()
							.is_some_and(|session| session.stage().is_over())
					})
			});
			rig.audio.push_gate.open();
			acting.join().expect("acted");
		}
	});
	let finished = rig.recorder.finish(A).await;
	acting.join().expect("acted");
	finished
}

#[tokio::test(start_paused = true)]
async fn only_a_sign_out_or_a_page_that_is_gone_takes_the_message_being_encoded(
) {
	for reason in EndReason::ALL {
		let rig = Arc::new(Rig::new());

		let finished = finish_while_encoding(&rig, move |rig| {
			rig.recorder.end_all(reason)
		})
		.await;

		assert_eq!(rig.wiped(), 1);
		match reason {
			EndReason::SignedOut | EndReason::Closed => {
				assert_eq!(finished, None, "{reason:?}");
				assert!(rig.recorder.0.desk().recordings.is_empty());
				assert_ended(&rig, reason).await;
			}
			EndReason::DeviceLost
			| EndReason::Interrupted
			| EndReason::Silenced
			| EndReason::Hidden
			| EndReason::Unresponsive
			| EndReason::Failed => {
				assert!(finished.is_some(), "{reason:?}");
				rig.settle().await;
				assert_eq!(rig.closes(), 1);
				assert_eq!(rig.closing_words(), []);
				assert!(rig.recorder.claim(A).is_some(), "{reason:?}");
			}
		}
	}
}

#[tokio::test(start_paused = true)]
async fn a_capture_that_reports_hiding_spares_the_message_being_encoded() {
	let rig = Arc::new(Rig::new());

	let finished =
		finish_while_encoding(&rig, |rig| rig.fail(CaptureFailure::Hidden))
			.await;

	assert!(finished.is_some());
	assert!(rig.recorder.claim(A).is_some());
	rig.settle().await;
	assert_eq!(rig.closing_words(), []);
}

#[tokio::test(start_paused = true)]
async fn every_reason_ends_a_live_session_at_once() {
	for reason in EndReason::ALL {
		let rig = Rig::new();
		rig.record(A).await;
		rig.settle().await;
		assert!(rig.kept_samples() > 0);

		rig.recorder.end_all(reason);

		assert!(!rig.say());
		assert_eq!(rig.wiped(), 1);
		assert_ended(&rig, reason).await;
	}
}

#[tokio::test(start_paused = true)]
async fn every_reason_ends_a_session_that_waits_for_begin() {
	for reason in EndReason::ALL {
		let rig = Rig::new();
		assert_eq!(rig.start(A).await, StartOutcome::Ready);

		rig.recorder.end_all(reason);

		assert_ended(&rig, reason).await;
	}
}

#[tokio::test(start_paused = true)]
async fn every_capture_failure_ends_a_live_session() {
	for (failure, reason) in [
		(CaptureFailure::DeviceLost, EndReason::DeviceLost),
		(CaptureFailure::Interrupted, EndReason::Interrupted),
		(CaptureFailure::Silenced, EndReason::Silenced),
		(CaptureFailure::Hidden, EndReason::Hidden),
		(CaptureFailure::Failed("gone".into()), EndReason::Failed),
	] {
		let rig = Rig::new();
		rig.record(A).await;
		rig.settle().await;

		rig.fail(failure);

		assert!(!rig.say());
		assert_ended(&rig, reason).await;
	}
}

#[tokio::test(start_paused = true)]
async fn only_the_first_reason_is_told() {
	let rig = Rig::new();
	rig.record(A).await;

	rig.fail(CaptureFailure::Interrupted);
	rig.recorder.end_all(EndReason::SignedOut);
	rig.fail(CaptureFailure::DeviceLost);

	assert_ended(&rig, EndReason::Interrupted).await;
}

#[tokio::test(start_paused = true)]
async fn an_encoder_bug_ends_the_session_and_wipes_it() {
	let rig = Rig::new();
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	assert!(rig.begin(A));
	assert!(rig.say());
	rig.audio.panics.store(true, Ordering::SeqCst);

	assert!(!rig.say());

	assert_ended(&rig, EndReason::Failed).await;
}

#[tokio::test(start_paused = true)]
async fn an_encoder_bug_while_finishing_leaves_nothing_to_send() {
	let rig = Rig::new();
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	assert!(rig.begin(A));
	assert!(rig.say());
	rig.audio.panics.store(true, Ordering::SeqCst);

	assert_eq!(rig.recorder.finish(A).await, None);

	assert_ended(&rig, EndReason::Failed).await;
}

async fn recorder_with(
	rig: &Rig,
	microphone: impl Microphone,
) -> VoiceRecorder {
	let audio: Arc<Audio> = rig.audio.clone();
	let recorder = VoiceRecorder::new(Surroundings {
		microphone: Arc::new(microphone),
		main_thread: rig.main_thread.clone(),
		wall_clock: rig.wall_clock.clone(),
		new_encoder: Arc::new(move || Box::new(FakeEncoder(audio.clone()))),
		runtime: Handle::current(),
	});
	recorder.expect(A);
	recorder
}

#[tokio::test(start_paused = true)]
async fn a_failure_reported_by_the_capture_thread_does_not_deadlock() {
	struct Joining(std::thread::JoinHandle<()>);

	impl OpenMicrophone for Joining {
		fn close(self: Box<Self>) {
			self.0.join().expect("capture thread");
		}
	}

	struct Failing(Arc<Gate>);

	impl Microphone for Failing {
		fn request_access(&self) -> AccessRequest<'_> {
			Box::pin(std::future::ready(Ok(Access::Granted)))
		}

		fn open(
			&self,
			sink: PcmSink,
		) -> Result<Box<dyn OpenMicrophone>, OpenError> {
			let fails = self.0.clone();
			Ok(Box::new(Joining(std::thread::spawn(move || {
				fails.pass();
				assert!(sink.hand_over(&mut [1; 1600]));
				sink.fail(CaptureFailure::DeviceLost);
				assert!(!sink.hand_over(&mut [1; 1600]));
			}))))
		}
	}

	let gate = Arc::new(Gate::default());
	gate.close();
	let rig = Rig::new();
	let recorder = recorder_with(&rig, Failing(gate.clone())).await;
	assert_eq!(recorder.start(rig.request(A)).await, StartOutcome::Ready);
	assert!(recorder.begin(A));
	let session = recorder.0.desk().session(A).expect("session");

	gate.open();
	tokio::task::spawn_blocking({
		let session = session.clone();
		move || {
			while !session.stage().is_over() {
				std::thread::sleep(Duration::from_millis(1));
			}
		}
	})
	.await
	.expect("the capture thread ends the session");
	let turn = recorder.0.turn.acquire().await;

	assert!(turn.is_ok(), "the mic was not closed");
	sleep(TICK).await;
	assert_eq!(rig.closing_words(), ended(EndReason::DeviceLost));
}

#[tokio::test(start_paused = true)]
async fn ending_waits_for_the_buffer_being_encoded_and_then_wipes_it() {
	let rig = Arc::new(Rig::new());
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	assert!(rig.begin(A));
	rig.audio.push_gate.close();
	let capturing = std::thread::spawn({
		let sink = rig.sink();
		move || sink.hand_over(&mut [1; 1600])
	});
	while !rig.audio.encoding.load(Ordering::SeqCst) {
		std::thread::sleep(Duration::from_millis(1));
	}
	let ending = std::thread::spawn({
		let rig = rig.clone();
		move || rig.recorder.end_all(EndReason::Closed)
	});
	std::thread::sleep(Duration::from_millis(50));
	assert_eq!(rig.wiped(), 0);

	rig.audio.push_gate.open();
	capturing.join().expect("capture");
	ending.join().expect("end_all returns");

	assert_eq!(rig.wiped(), 1);
	assert_ended(&rig, EndReason::Closed).await;
}

#[tokio::test(start_paused = true)]
async fn a_buffer_that_waited_while_the_page_finished_is_not_kept() {
	let rig = Rig::new();
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	assert!(rig.begin(A));
	let session = rig.recorder.0.desk().session(A).expect("session");
	rig.audio.push_gate.close();
	let capture = |sink: PcmSink| {
		std::thread::spawn(move || sink.hand_over(&mut [1; 1600]))
	};
	let encoded = capture(rig.sink());
	while !rig.audio.encoding.load(Ordering::SeqCst) {
		std::thread::sleep(Duration::from_millis(1));
	}
	let waiting = capture(rig.sink());
	std::thread::sleep(Duration::from_millis(50));

	assert!(session.stop());
	rig.audio.push_gate.open();

	encoded.join().expect("encoded");
	assert!(!waiting.join().expect("waiting"));
	assert_eq!(rig.kept_samples(), 1600);
}

#[tokio::test(start_paused = true)]
async fn the_mic_is_closed_without_holding_up_whoever_ends_the_session() {
	let rig = Rig::new();
	rig.record(A).await;
	rig.microphone.closes.gate.close();

	rig.recorder.end_all(EndReason::Closed);

	assert_eq!(rig.wiped(), 1);
	assert_eq!(rig.closes(), 0);
	let session_lock_is_free = rig.recorder.0.desk.try_lock().is_ok();
	assert!(session_lock_is_free);
	rig.microphone.closes.gate.open();
	assert_ended(&rig, EndReason::Closed).await;
}

#[tokio::test(start_paused = true)]
async fn signing_out_ends_a_live_session() {
	let rig = Rig::new();
	rig.record(A).await;

	rig.sessions.send_replace(None);

	assert_ended(&rig, EndReason::SignedOut).await;
}

#[tokio::test(start_paused = true)]
async fn another_account_ends_a_live_session() {
	let rig = Rig::new();
	rig.record(A).await;

	rig.sessions.send_replace(signed_in("7"));

	assert_ended(&rig, EndReason::SignedOut).await;
}

#[tokio::test(start_paused = true)]
async fn a_refreshed_token_does_not_end_the_session() {
	let rig = Rig::new();
	rig.record(A).await;

	rig.sessions.send_replace(signed_in(PROFILE));
	sleep(Duration::from_secs(2)).await;

	assert_eq!(rig.closing_words(), []);
	assert!(rig.recorder.finish(A).await.is_some());
}

#[tokio::test(start_paused = true)]
async fn signing_out_while_waiting_for_begin_ends_the_session() {
	let rig = Rig::new();
	assert_eq!(rig.start(A).await, StartOutcome::Ready);

	rig.sessions.send_replace(None);

	assert_ended(&rig, EndReason::SignedOut).await;
}

#[tokio::test(start_paused = true)]
async fn a_late_begin_is_refused() {
	let rig = Rig::new();
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	rig.keep_talking();
	sleep(BEGIN_DEADLINE + 2 * TICK).await;

	assert!(!rig.recorder.begin(A));

	assert_eq!(rig.kept_samples(), 0);
	assert_ended(&rig, EndReason::Unresponsive).await;
}

#[tokio::test(start_paused = true)]
async fn a_begin_just_in_time_is_accepted() {
	let rig = Rig::new();
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	rig.keep_talking();
	sleep(BEGIN_DEADLINE - 2 * TICK).await;

	assert!(rig.recorder.begin(A));
	assert!(rig.recorder.begin(A));
	sleep(Duration::from_secs(1)).await;

	assert!(rig.kept_samples() > 0);
	assert_eq!(rig.closing_words(), []);
}

#[tokio::test(start_paused = true)]
async fn begin_is_only_for_the_session_that_is_ready() {
	let rig = Rig::new();
	assert!(!rig.recorder.begin(A));
	assert_eq!(rig.start(A).await, StartOutcome::Ready);

	assert!(!rig.recorder.begin(B));
	assert!(rig.say());

	assert_eq!(rig.kept_samples(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_cancel_that_arrives_first_stops_the_start() {
	let rig = Rig::new();
	rig.recorder.cancel(A);

	assert_eq!(rig.start(A).await, refused(Refusal::Canceled));
	assert_eq!(rig.start(A).await, refused(Refusal::Canceled));

	assert_eq!(rig.opens(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_cancel_for_another_attempt_changes_nothing() {
	let rig = Rig::new();
	rig.recorder.cancel(B);
	rig.record(A).await;
	rig.recorder.cancel(B);
	sleep(Duration::from_secs(1)).await;

	assert_eq!(rig.closing_words(), []);
	assert!(rig.recorder.finish(A).await.is_some());
}

#[tokio::test(start_paused = true)]
async fn a_cancel_during_opening_is_answered_before_the_mic_opens() {
	let rig = Rig::new();
	rig.microphone.open_gate.close();
	let starting = rig.start_in_background(A);
	rig.until_opening().await;

	rig.recorder.cancel(A);

	assert_eq!(starting.await.expect("start"), refused(Refusal::Canceled));
	assert_eq!(rig.wiped(), 1);
	assert_eq!(rig.closes(), 0);
	rig.microphone.open_gate.open();
	rig.settle().await;
	assert_nothing_is_kept(&rig);
	assert_eq!(rig.events(), []);
}

#[tokio::test(start_paused = true)]
async fn canceling_a_live_session_wipes_it_without_an_event() {
	let rig = Rig::new();
	rig.record(A).await;
	rig.settle().await;

	rig.recorder.cancel(A);
	rig.recorder.cancel(A);
	rig.settle().await;

	assert_nothing_is_kept(&rig);
	assert_eq!(rig.closing_words(), []);
	assert_eq!(rig.start(A).await, refused(Refusal::Canceled));
	assert_eq!(rig.opens(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_new_page_cancels_everything() {
	let rig = Rig::new();
	rig.record(A).await;
	rig.settle().await;
	assert!(rig.recorder.finish(A).await.is_some());
	rig.record(B).await;

	rig.recorder.cancel_everything();
	rig.settle().await;

	assert!(rig.recorder.claim(A).is_none());
	assert_eq!(rig.recorder.pong(B, true), Standing::Over);
	assert_eq!(rig.wiped(), 2);
	assert_eq!(rig.closes(), 2);
	assert_eq!(rig.closing_words(), []);
}

#[tokio::test(start_paused = true)]
async fn the_same_start_twice_opens_the_mic_once() {
	let rig = Rig::new();
	rig.microphone.open_gate.close();
	let first = rig.start_in_background(A);
	let second = rig.start_in_background(A);
	rig.until_opening().await;

	rig.microphone.open_gate.open();

	assert_eq!(first.await.expect("first"), StartOutcome::Ready);
	assert_eq!(second.await.expect("second"), StartOutcome::Ready);
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	assert_eq!(rig.opens(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_repeated_start_is_refused_for_the_same_reason() {
	let rig = Rig::new();
	*rig.microphone.refusal.lock().unwrap() = Some(OpenError::Muted);
	assert_eq!(rig.start(A).await, refused(Refusal::Muted));
	*rig.microphone.refusal.lock().unwrap() = None;

	assert_eq!(rig.start(A).await, refused(Refusal::Muted));

	assert_eq!(rig.opens(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_repeated_start_never_reopens_a_session_that_ended() {
	let rig = Rig::new();
	rig.record(A).await;
	rig.recorder.end_all(EndReason::Hidden);
	rig.settle().await;

	assert_eq!(rig.start(A).await, refused(Refusal::Canceled));

	assert_eq!(rig.opens(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_new_start_ends_the_open_session_first() {
	let rig = Rig::new();
	rig.record(A).await;
	rig.settle().await;
	rig.microphone.closes.gate.close();
	let starting = rig.start_in_background(B);
	tokio::task::yield_now().await;
	assert_eq!(rig.wiped(), 1);
	assert_eq!(rig.opens(), 1, "opened while the old mic is still closing");

	rig.microphone.closes.gate.open();

	assert_eq!(starting.await.expect("start"), StartOutcome::Ready);
	assert_eq!(rig.closes(), 1);
	assert_eq!(rig.opens(), 2);
	assert_eq!(rig.recorder.pong(A, true), Standing::Over);
	assert!(rig.begin(B));
	assert_eq!(rig.closing_words(), ended(EndReason::Closed));
}

#[tokio::test(start_paused = true)]
async fn a_new_start_leaves_the_finished_message_alone() {
	let rig = Rig::new();
	rig.record(A).await;
	rig.settle().await;
	rig.microphone.closes.gate.close();
	assert!(rig.recorder.finish(A).await.is_some());
	let starting = rig.start_in_background(B);
	tokio::task::yield_now().await;
	assert_eq!(rig.opens(), 1, "opened while the old mic is still closing");

	rig.microphone.closes.gate.open();

	assert_eq!(starting.await.expect("start"), StartOutcome::Ready);
	assert!(rig.recorder.claim(A).is_some());
	assert!(rig.begin(B));
	assert_eq!(rig.closing_words(), []);
}

#[tokio::test(start_paused = true)]
async fn canceling_while_the_last_audio_is_encoded_leaves_nothing_to_send() {
	for everything in [false, true] {
		let rig = Arc::new(Rig::new());

		let finished =
			finish_while_encoding(&rig, move |rig| match everything {
				true => rig.recorder.cancel_everything(),
				false => rig.recorder.cancel(A),
			})
			.await;

		assert_eq!(finished, None);
		rig.settle().await;
		assert_nothing_is_kept(&rig);
		assert_eq!(rig.closing_words(), []);
	}
}

#[tokio::test(start_paused = true)]
async fn a_mic_that_outlives_its_close_keeps_the_next_start_busy() {
	let rig = Rig::new();
	rig.record(A).await;
	rig.settle().await;
	rig.microphone.closes.give_up.store(true, Ordering::SeqCst);

	assert!(rig.recorder.finish(A).await.is_some());
	assert_eq!(rig.start(B).await, refused(Refusal::Busy));
	assert_eq!(rig.closes(), 1);
	assert_eq!(rig.opens(), 1);

	rig.microphone.closes.still_running.lock().unwrap().clear();
	assert_eq!(rig.start("attempt-c").await, StartOutcome::Ready);
	assert_eq!(rig.opens(), 2);
}

#[tokio::test(start_paused = true)]
async fn the_mic_is_wanted_until_the_recording_ends() {
	let rig = Rig::new();
	rig.microphone.open_gate.close();
	let starting = rig.start_in_background(A);
	rig.until_opening().await;
	assert!(rig.sink().wanted(), "opening");

	rig.microphone.open_gate.open();
	assert_eq!(starting.await.expect("start"), StartOutcome::Ready);
	assert!(rig.sink().wanted(), "ready");

	assert!(rig.begin(A));
	assert!(rig.sink().wanted(), "live");

	assert!(rig.recorder.finish(A).await.is_some());
	assert!(!rig.sink().wanted(), "finished");
}

#[tokio::test(start_paused = true)]
async fn a_full_recording_no_longer_wants_the_mic() {
	let rig = Rig::new();
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	assert!(rig.begin(A));

	assert!(!rig.sink().hand_over(&mut vec![1; MAX_SAMPLES]));

	assert!(!rig.sink().wanted());
}

#[tokio::test(start_paused = true)]
async fn whatever_ends_a_session_that_is_opening_makes_the_mic_unwanted() {
	let enders: [&dyn Fn(&Rig); 5] = [
		&|rig| rig.recorder.cancel(A),
		&|rig| rig.recorder.cancel_everything(),
		&|rig| rig.recorder.end_all(EndReason::Closed),
		&|rig| rig.recorder.end_all(EndReason::SignedOut),
		&|rig| rig.recorder.end_all(EndReason::Hidden),
	];
	for end in enders {
		let rig = Rig::new();
		rig.microphone.open_gate.close();
		let starting = rig.start_in_background(A);
		rig.until_opening().await;

		end(&rig);

		assert!(!rig.sink().wanted());
		rig.microphone.open_gate.open();
		assert!(starting.await.is_ok());
	}
}

#[test]
fn a_session_that_ended_before_the_mic_was_touched_never_opens_it() {
	let runtime = tokio::runtime::Builder::new_current_thread()
		.enable_all()
		.start_paused(true)
		.max_blocking_threads(1)
		.build()
		.expect("runtime");
	runtime.block_on(async {
		let rig = Rig::new();
		let busy = Arc::new(Gate::default());
		busy.close();
		let occupied = tokio::task::spawn_blocking({
			let busy = busy.clone();
			move || busy.pass()
		});
		let starting = rig.start_in_background(A);
		tokio::task::yield_now().await;

		rig.recorder.cancel(A);
		assert_eq!(starting.await.expect("start"), refused(Refusal::Canceled));
		busy.open();
		occupied.await.expect("the only blocking thread");
		tokio::task::spawn_blocking(|| ()).await.expect("its queue");

		assert_eq!(rig.opens(), 0);
	});
}

#[tokio::test(start_paused = true)]
async fn an_ended_session_leaves_the_mic_to_the_next_one_at_once() {
	struct Silent {
		opened: Arc<Gate>,
		next: FakeMicrophone,
	}

	impl Microphone for Silent {
		fn request_access(&self) -> AccessRequest<'_> {
			self.next.request_access()
		}

		fn open(
			&self,
			sink: PcmSink,
		) -> Result<Box<dyn OpenMicrophone>, OpenError> {
			if self.opened.is_open() {
				return self.next.open(sink);
			}
			self.opened.open();
			let opened_at = std::time::Instant::now();
			while sink.wanted() && opened_at.elapsed() < TURN_PATIENCE {
				std::thread::sleep(Duration::from_millis(1));
			}
			Err(OpenError::Failed("the session is over".to_owned()))
		}
	}

	let opened = Arc::new(Gate::default());
	opened.close();
	let rig = Rig::new();
	let silent = Silent {
		opened: opened.clone(),
		next: FakeMicrophone::default(),
	};
	let recorder = recorder_with(&rig, silent).await;
	let first = tokio::spawn({
		let recorder = recorder.clone();
		let request = rig.request(A);
		async move { recorder.start(request).await }
	});
	while !opened.is_open() {
		tokio::task::yield_now().await;
		std::thread::sleep(Duration::from_millis(1));
	}

	recorder.expect(B);
	let asked_at = std::time::Instant::now();
	let second = recorder.start(rig.request(B)).await;

	assert_eq!(second, StartOutcome::Ready);
	assert!(asked_at.elapsed() < Duration::from_secs(1));
	assert_eq!(first.await.expect("first"), refused(Refusal::Canceled));
}

#[tokio::test(start_paused = true)]
async fn the_channel_of_a_repeated_start_lives_as_long_as_the_session() {
	let rig = Rig::new();
	rig.record(A).await;
	let repeated = Arc::new(());
	let channel = Arc::downgrade(&repeated);
	let mut request = rig.request(A);
	request.events = Arc::new(move |_| drop(repeated.clone()));
	rig.recorder.expect(A);

	assert_eq!(rig.recorder.start(request).await, StartOutcome::Ready);
	assert!(channel.upgrade().is_some(), "unregisters the live callback");

	rig.recorder.cancel(A);
	*rig.microphone.sink.lock().unwrap() = None;
	sleep(2 * TICK).await;
	assert!(channel.upgrade().is_none());
}

#[tokio::test(start_paused = true)]
async fn a_start_whose_page_is_gone_never_opens_the_mic() {
	let forgotten: [&dyn Fn(&Rig); 4] = [
		&|rig| rig.recorder.cancel_everything(),
		&|rig| rig.recorder.end_all(EndReason::Closed),
		&|rig| rig.recorder.end_all(EndReason::SignedOut),
		&|rig| rig.recorder.end_all(EndReason::Hidden),
	];
	for forget in forgotten {
		let rig = Rig::new();
		rig.recorder.expect(A);
		forget(&rig);

		let outcome = rig.recorder.start(rig.request(A)).await;

		assert_eq!(outcome, refused(Refusal::Canceled));
		assert_eq!(rig.opens(), 0);
		assert_eq!(rig.start(B).await, StartOutcome::Ready);
	}
}

#[tokio::test(start_paused = true)]
async fn a_start_of_a_page_that_is_gone_leaves_the_new_page_alone() {
	let rig = Rig::new();
	rig.recorder.expect(A);
	rig.recorder.end_all(EndReason::Closed);
	rig.record(B).await;

	let outcome = rig.recorder.start(rig.request(A)).await;

	assert_eq!(outcome, refused(Refusal::Canceled));
	assert_eq!(rig.recorder.pong(B, true), Standing::Recording);
	assert_eq!(rig.closing_words(), []);
}

#[tokio::test(start_paused = true)]
async fn a_start_is_expected_once_and_leaves_the_others_expected() {
	let rig = Rig::new();
	rig.recorder.expect(A);
	rig.recorder.expect(B);

	let first = rig.recorder.start(rig.request(A)).await;

	assert_eq!(first, StartOutcome::Ready);
	assert!(!rig.recorder.expects(A));
	assert!(rig.recorder.expects(B));
}

#[tokio::test(start_paused = true)]
async fn expected_attempts_are_remembered_within_bounds() {
	let rig = Rig::new();
	for attempt in 0..2 * REMEMBERED_ATTEMPTS {
		rig.recorder.expect(&attempt.to_string());
	}

	assert_eq!(rig.recorder.0.desk().expected.len(), REMEMBERED_ATTEMPTS);
	let newest = (2 * REMEMBERED_ATTEMPTS - 1).to_string();
	assert!(rig.recorder.expects(&newest));
}

#[tokio::test(start_paused = true)]
async fn a_mic_that_never_closes_keeps_the_next_start_busy() {
	let rig = Arc::new(Rig::new());
	let turn = rig.recorder.0.turn.clone().acquire_owned().await;

	assert_eq!(rig.start(A).await, refused(Refusal::Busy));

	drop(turn);
	assert_eq!(rig.opens(), 0);
	assert_eq!(rig.wiped(), 1);
	assert_eq!(rig.start(B).await, StartOutcome::Ready);
}

#[tokio::test(start_paused = true)]
async fn a_page_reload_during_opening_refuses_and_closes_the_mic() {
	let rig = Rig::new();
	rig.microphone.open_gate.close();
	let starting = rig.start_in_background(A);
	rig.until_opening().await;

	rig.recorder.end_all(EndReason::Closed);
	rig.microphone.open_gate.open();

	assert_eq!(starting.await.expect("start"), refused(Refusal::Canceled));
	rig.settle().await;
	assert_nothing_is_kept(&rig);
	assert_eq!(rig.events(), []);
}

#[tokio::test(start_paused = true)]
async fn an_account_that_changed_before_the_mic_opened_is_refused() {
	for changed in [None, signed_in("7")] {
		let rig = Rig::new();
		rig.microphone.open_gate.close();
		let starting = rig.start_in_background(A);
		rig.until_opening().await;

		let changed_at = std::time::Instant::now();
		rig.sessions.send_replace(changed);

		assert_eq!(starting.await.expect("start"), refused(Refusal::SignedOut));
		assert!(changed_at.elapsed() < Duration::from_secs(1));
		assert!(!rig.sink().wanted(), "opens for nobody");
		rig.microphone.open_gate.open();
		rig.settle().await;
		assert_nothing_is_kept(&rig);
	}
}

#[tokio::test(start_paused = true)]
async fn whatever_ends_the_session_during_opening_is_the_refusal() {
	for (reason, refusal) in [
		(EndReason::Closed, Refusal::Canceled),
		(EndReason::SignedOut, Refusal::SignedOut),
		(EndReason::Hidden, Refusal::Hidden),
		(EndReason::Interrupted, Refusal::Busy),
		(EndReason::Silenced, Refusal::Muted),
		(EndReason::DeviceLost, Refusal::NoMicrophone),
		(EndReason::Failed, Refusal::Failed),
		(EndReason::Unresponsive, Refusal::Failed),
	] {
		let rig = Rig::new();
		rig.microphone.open_gate.close();
		let starting = rig.start_in_background(A);
		rig.until_opening().await;

		rig.recorder.end_all(reason);
		rig.microphone.open_gate.open();

		assert_eq!(starting.await.expect("start"), refused(refusal));
		rig.settle().await;
		assert_nothing_is_kept(&rig);
		assert_eq!(rig.events(), []);
	}
}

#[tokio::test(start_paused = true)]
async fn nobody_signed_in_is_refused() {
	let rig = Rig::new();
	rig.sessions.send_replace(None);

	assert_eq!(rig.start(A).await, refused(Refusal::SignedOut));

	assert_eq!(rig.opens(), 0);
}

#[tokio::test(start_paused = true)]
async fn only_a_permission_given_earlier_opens_the_mic() {
	for (access, refusal) in [
		(Ok(Access::JustGranted), Refusal::PermissionGranted),
		(Ok(Access::Declined), Refusal::PermissionDeclined),
		(Ok(Access::Blocked), Refusal::PermissionBlocked),
		(Err(OpenError::NoMicrophone), Refusal::NoMicrophone),
		(Err(OpenError::Hidden), Refusal::Hidden),
		(Err(OpenError::Failed("no".into())), Refusal::Failed),
	] {
		let rig = Rig::new();
		*rig.microphone.access.lock().unwrap() = access;

		assert_eq!(rig.start(A).await, refused(refusal));

		assert_eq!(rig.opens(), 0);
		assert_eq!(rig.wiped(), 1);
	}
}

#[tokio::test(start_paused = true)]
async fn a_mic_that_cannot_be_opened_is_refused() {
	for (error, refusal) in [
		(OpenError::NoMicrophone, Refusal::NoMicrophone),
		(OpenError::Blocked, Refusal::PermissionBlocked),
		(OpenError::Muted, Refusal::Muted),
		(OpenError::Busy, Refusal::Busy),
		(OpenError::Hidden, Refusal::Hidden),
		(OpenError::Failed("no".into()), Refusal::Failed),
	] {
		let rig = Rig::new();
		*rig.microphone.refusal.lock().unwrap() = Some(error);

		assert_eq!(rig.start(A).await, refused(refusal));

		assert_eq!(rig.wiped(), 1);
		assert_eq!(rig.closes(), 0);
		assert!(!rig.say());
	}
}

async fn canceled_during_the_prompt(
	access: Result<Access, OpenError>,
) -> (Rig, StartOutcome) {
	let prompt = Arc::new(Notify::new());
	let rig = Rig::with(FakeMicrophone {
		prompt: Some(prompt.clone()),
		..FakeMicrophone::default()
	});
	*rig.microphone.access.lock().unwrap() = access;
	let starting = rig.start_in_background(A);
	sleep(Duration::from_secs(30)).await;

	rig.recorder.cancel(A);
	sleep(Duration::from_secs(1)).await;
	assert_eq!(rig.wiped(), 1);
	assert!(!starting.is_finished());
	prompt.notify_one();

	let outcome = starting.await.expect("start");
	(rig, outcome)
}

#[tokio::test(start_paused = true)]
async fn what_stands_in_the_way_is_told_even_after_the_user_let_go() {
	for (access, refusal) in [
		(Ok(Access::JustGranted), Refusal::PermissionGranted),
		(Ok(Access::Declined), Refusal::PermissionDeclined),
		(Ok(Access::Blocked), Refusal::PermissionBlocked),
		(Err(OpenError::NoMicrophone), Refusal::NoMicrophone),
		(Err(OpenError::Muted), Refusal::Muted),
	] {
		let (rig, outcome) = canceled_during_the_prompt(access).await;

		assert_eq!(outcome, refused(refusal));
		assert_eq!(rig.opens(), 0);
		assert_eq!(rig.start(A).await, refused(refusal));
	}
}

#[tokio::test(start_paused = true)]
async fn a_canceled_start_never_opens_the_mic_once_access_is_given() {
	let (rig, outcome) = canceled_during_the_prompt(Ok(Access::Granted)).await;

	assert_eq!(outcome, refused(Refusal::Canceled));
	rig.settle().await;
	assert_eq!(rig.opens(), 0);
	assert_eq!(rig.start(A).await, refused(Refusal::Canceled));
}

#[tokio::test(start_paused = true)]
async fn a_start_that_is_dropped_midway_ends_its_session() {
	let rig = Rig::new();
	rig.microphone.open_gate.close();
	let starting = rig.start_in_background(A);
	rig.until_opening().await;

	starting.abort();
	assert!(starting.await.is_err());
	rig.microphone.open_gate.open();
	rig.settle().await;

	assert_nothing_is_kept(&rig);
	assert_eq!(rig.start(A).await, refused(Refusal::Canceled));
	assert_eq!(rig.start(B).await, StartOutcome::Ready);
}

#[tokio::test(start_paused = true)]
async fn a_page_that_answers_is_pinged_every_two_seconds() {
	let rig = Rig::new();
	rig.record(A).await;

	rig.pong_for(A, 5 * PING_EVERY).await;

	assert!((4..=5).contains(&rig.pings()), "{}", rig.pings());
	assert_eq!(rig.closing_words(), []);
}

#[tokio::test(start_paused = true)]
async fn at_most_one_ping_goes_unanswered() {
	let rig = Rig::new();
	rig.record(A).await;

	sleep(PAGE_DEADLINE - Duration::from_secs(1)).await;

	assert_eq!(rig.pings(), 1);
	assert_eq!(rig.closing_words(), []);
}

#[tokio::test(start_paused = true)]
async fn a_page_busy_for_ten_seconds_keeps_recording() {
	let rig = Rig::new();
	rig.record(A).await;
	for _ in 0..4 {
		sleep(Duration::from_secs(10)).await;
		assert_eq!(rig.recorder.pong(A, true), Standing::Recording);
	}

	assert_eq!(rig.closing_words(), []);
	assert!(rig.recorder.finish(A).await.is_some());
}

#[tokio::test(start_paused = true)]
async fn a_page_that_is_gone_ends_the_session_at_the_deadline() {
	let rig = Rig::new();
	rig.record(A).await;
	sleep(PAGE_DEADLINE - TICK).await;
	assert_eq!(rig.closing_words(), []);

	sleep(2 * TICK).await;

	assert_ended(&rig, EndReason::Unresponsive).await;
}

#[tokio::test(start_paused = true)]
async fn a_blocked_main_thread_freezes_the_page_deadline() {
	let rig = Rig::new();
	rig.record(A).await;
	sleep(Duration::from_secs(10)).await;
	rig.main_thread.block();
	sleep(Duration::from_secs(30)).await;
	assert_eq!(rig.closing_words(), []);
	rig.main_thread.unblock();
	sleep(Duration::from_secs(3)).await;
	assert_eq!(rig.closing_words(), []);

	assert_eq!(rig.recorder.pong(A, true), Standing::Recording);
	sleep(PAGE_DEADLINE - Duration::from_secs(4)).await;

	assert_eq!(rig.closing_words(), []);
}

#[tokio::test(start_paused = true)]
async fn the_frozen_page_deadline_resumes_where_it_stopped() {
	let rig = Rig::new();
	rig.record(A).await;
	sleep(Duration::from_secs(10)).await;
	rig.main_thread.block();
	sleep(Duration::from_secs(20)).await;
	rig.main_thread.unblock();
	sleep(Duration::from_secs(9)).await;
	assert_eq!(rig.closing_words(), []);

	sleep(Duration::from_secs(2)).await;

	assert_ended(&rig, EndReason::Unresponsive).await;
}

#[tokio::test(start_paused = true)]
async fn a_main_thread_blocked_for_too_long_ends_the_session() {
	let rig = Rig::new();
	rig.record(A).await;
	rig.main_thread.block();
	sleep(PAGE_CEILING - 2 * TICK).await;
	assert_eq!(rig.closing_words(), []);
	assert_eq!(rig.main_thread.unanswered(), 1);

	sleep(3 * TICK).await;

	assert_ended(&rig, EndReason::Unresponsive).await;
}

#[tokio::test(start_paused = true)]
async fn a_hidden_page_ends_the_session() {
	let rig = Rig::new();
	rig.record(A).await;

	assert_eq!(rig.recorder.pong(A, false), Standing::Over);

	assert_ended(&rig, EndReason::Hidden).await;
}

#[tokio::test(start_paused = true)]
async fn a_pong_for_an_unknown_session_is_told_it_is_not_live() {
	let rig = Rig::new();
	rig.record(A).await;

	assert_eq!(rig.recorder.pong(B, true), Standing::Over);
	assert_eq!(rig.recorder.pong(B, false), Standing::Over);

	assert_eq!(rig.recorder.pong(A, true), Standing::Recording);
}

#[tokio::test(start_paused = true)]
async fn a_message_released_before_the_app_was_hidden_is_still_sent() {
	let rig = Rig::new();
	rig.record(A).await;
	rig.settle().await;
	rig.microphone.closes.gate.close();
	assert!(rig.recorder.finish(A).await.is_some());

	assert_eq!(rig.recorder.pong(A, false), Standing::Over);
	rig.fail(CaptureFailure::Hidden);
	rig.recorder.end_all(EndReason::Hidden);
	rig.microphone.closes.gate.open();
	rig.settle().await;

	assert_eq!(rig.closing_words(), []);
	assert!(rig.recorder.claim(A).is_some());
}

#[tokio::test(start_paused = true)]
async fn a_message_that_survived_hiding_still_expires_and_dies_with_the_page() {
	for end in [None, Some(EndReason::Closed), Some(EndReason::SignedOut)] {
		let rig = finished_rig().await;
		rig.recorder.end_all(EndReason::Hidden);
		assert_eq!(rig.recorder.0.desk().recordings.len(), 1);

		match end {
			Some(reason) => rig.recorder.end_all(reason),
			None => sleep(UNSENT_LIFETIME + Duration::from_secs(1)).await,
		}

		assert!(rig.recorder.0.desk().recordings.is_empty());
	}
}

#[tokio::test(start_paused = true)]
async fn a_mic_that_falls_silent_ends_the_session() {
	let rig = Rig::new();
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	assert!(rig.begin(A));
	assert!(rig.say());
	sleep(NO_PCM).await;
	assert_eq!(rig.closing_words(), []);

	sleep(2 * TICK).await;

	assert_ended(&rig, EndReason::DeviceLost).await;
}

#[tokio::test(start_paused = true)]
async fn a_slow_open_does_not_count_as_a_silent_mic() {
	let prompt = Arc::new(Notify::new());
	let rig = Rig::with(FakeMicrophone {
		prompt: Some(prompt.clone()),
		..FakeMicrophone::default()
	});
	let starting = rig.start_in_background(A);
	sleep(10 * NO_PCM).await;
	prompt.notify_one();

	assert_eq!(starting.await.expect("start"), StartOutcome::Ready);
	assert!(rig.begin(A));
	rig.keep_talking();
	sleep(NO_PCM + 2 * TICK).await;

	assert_eq!(rig.closing_words(), []);
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_slept_ends_the_session() {
	let rig = Rig::new();
	rig.record(A).await;
	sleep(Duration::from_secs(1)).await;

	rig.wall_clock.sleep_through(Duration::from_secs(6));

	assert_ended(&rig, EndReason::Interrupted).await;
}

#[tokio::test(start_paused = true)]
async fn a_corrected_clock_does_not_take_a_full_recording_with_it() {
	let rig = Rig::new();
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	assert!(rig.begin(A));
	assert!(!rig.sink().hand_over(&mut vec![1; MAX_SAMPLES]));

	rig.wall_clock.sleep_through(Duration::from_secs(3600));
	sleep(2 * TICK).await;
	tokio::time::advance(Duration::from_secs(6)).await;
	sleep(2 * TICK).await;

	assert_eq!(rig.closing_words(), []);
	assert!(rig.recorder.finish(A).await.is_some());
}

#[tokio::test(start_paused = true)]
async fn a_small_clock_correction_keeps_recording() {
	let rig = Rig::new();
	rig.record(A).await;

	rig.wall_clock.sleep_through(Duration::from_secs(4));
	sleep(Duration::from_secs(1)).await;

	assert_eq!(rig.closing_words(), []);
}

#[tokio::test(start_paused = true)]
async fn a_stalled_supervisor_ends_the_session() {
	let rig = Rig::new();
	rig.record(A).await;
	rig.settle().await;

	tokio::time::advance(Duration::from_secs(6)).await;

	assert_ended(&rig, EndReason::Interrupted).await;
}

#[tokio::test(start_paused = true)]
async fn the_page_hears_how_loud_it_is_twenty_times_a_second() {
	let rig = Rig::new();
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	assert!(rig.begin(A));
	sleep(TICK + LEVEL_EVERY / 2).await;
	let before = rig.levels().len();
	let mut told = Vec::new();

	for loudness in [900, 0, 3000, 12] {
		assert!(rig.say_at(loudness / 3));
		assert!(rig.say_at(loudness));
		sleep(LEVEL_EVERY).await;
		told.push(loudness as u16);
	}
	rig.settle().await;

	assert_eq!(rig.levels()[before..], told);
}

#[tokio::test(start_paused = true)]
async fn the_page_hears_no_level_of_sound_that_is_not_recorded() {
	let rig = Rig::new();
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	for _ in 0..15 {
		assert!(rig.say_at(5000));
		sleep(LEVEL_EVERY).await;
	}
	assert!(rig.levels().is_empty());

	assert!(rig.recorder.begin(A));
	assert!(rig.say_at(5000));
	sleep(2 * LEVEL_EVERY).await;
	assert!(
		rig.levels().is_empty(),
		"the first buffer reaches back before it"
	);

	assert!(rig.say_at(700));
	sleep(2 * LEVEL_EVERY).await;
	assert_eq!(rig.levels(), [700]);
}

#[tokio::test(start_paused = true)]
async fn a_level_is_told_once_and_only_for_new_sound() {
	let rig = Rig::new();
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	assert!(rig.begin(A));
	sleep(TICK).await;
	assert!(rig.say_at(700));

	sleep(10 * LEVEL_EVERY).await;

	assert_eq!(rig.levels(), [700]);
}

#[tokio::test(start_paused = true)]
async fn levels_stop_with_the_recording() {
	for stop in ["finish", "cancel", "end"] {
		let rig = Rig::new();
		assert_eq!(rig.start(A).await, StartOutcome::Ready);
		assert!(rig.begin(A));
		sleep(TICK).await;
		let sink = rig.sink();
		assert!(rig.say_at(700));
		match stop {
			"finish" => {
				rig.recorder.finish(A).await;
			}
			"cancel" => rig.recorder.cancel(A),
			_ => rig.recorder.end_all(EndReason::Closed),
		}

		for _ in 0..4 {
			sink.hand_over(&mut [5000; 320]);
			sleep(LEVEL_EVERY).await;
		}

		assert!(rig.levels().is_empty(), "{stop}");
	}
}

#[tokio::test(start_paused = true)]
async fn no_level_follows_the_limit() {
	let rig = Rig::new();
	rig.record(A).await;
	rig.pong_for(A, Duration::from_secs(64)).await;
	assert!(rig.levels().len() > 9 * 60);

	while rig.say_at(700) {}
	for _ in 0..4 {
		assert!(!rig.say_at(5000));
		sleep(LEVEL_EVERY).await;
	}

	let said = rig.said();
	let limit = said.iter().rposition(|event| *event == VoiceEvent::Limit);
	let after = &said[limit.expect("the limit was told") + 1..];
	assert!(
		after
			.iter()
			.all(|event| !matches!(event, VoiceEvent::Level { .. })),
		"{after:?}"
	);
	assert!(!rig.levels().contains(&700) && !rig.levels().contains(&5000));
}

#[tokio::test(start_paused = true)]
async fn the_cut_off_end_of_a_full_recording_is_not_heard() {
	let rig = Rig::new();
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	assert!(rig.begin(A));
	let session = rig.recorder.0.desk().session(A).expect("session");
	assert!(rig.sink().hand_over(&mut vec![100; MAX_SAMPLES - 200]));
	session.take_loudness();
	let mut last = vec![30_000; 400];
	last[..200].fill(100);

	assert!(!rig.sink().hand_over(&mut last));

	assert_eq!(session.take_loudness(), Some(100));
}

#[tokio::test(start_paused = true)]
async fn a_page_that_cannot_keep_up_is_spared_the_levels() {
	let rig = Rig::new();
	rig.record(A).await;
	sleep(4 * TICK).await;
	assert!(rig.levels().len() > 4);

	rig.main_thread.block();
	sleep(3 * TICK).await;
	let before = rig.levels().len();
	sleep(8 * TICK).await;
	assert_eq!(rig.levels().len(), before);

	rig.main_thread.unblock();
	sleep(4 * TICK).await;
	assert!(rig.levels().len() > before);
}

#[tokio::test(start_paused = true)]
async fn no_level_is_told_before_the_page_is_known_to_keep_up() {
	let rig = Rig::new();
	rig.main_thread.block();
	rig.record(A).await;

	sleep(8 * TICK).await;

	assert!(rig.levels().is_empty());
}

#[tokio::test(start_paused = true)]
async fn capture_stops_by_itself_at_sixty_five_seconds() {
	let rig = Rig::new();
	rig.record(A).await;
	rig.pong_for(A, Duration::from_secs(66)).await;

	assert_eq!(rig.kept_samples(), MAX_SAMPLES);
	assert_eq!(rig.closes(), 1);
	assert_eq!(
		rig.events()
			.iter()
			.filter(|event| **event == VoiceEvent::Limit)
			.count(),
		1
	);
	assert_eq!(rig.closing_words(), []);
	rig.pong_for(A, Duration::from_secs(5)).await;
	assert_eq!(
		rig.recorder.finish(A).await,
		Some(Finished {
			duration_ms: 65_000
		})
	);
	assert_eq!(rig.closes(), 1);
	assert!(rig.recorder.claim(A).is_some());
}

#[tokio::test(start_paused = true)]
async fn the_limit_cuts_the_buffer_that_crosses_it() {
	let rig = Rig::new();
	assert_eq!(rig.start(A).await, StartOutcome::Ready);
	assert!(rig.begin(A));
	let mut almost_full = vec![1; MAX_SAMPLES - 1];
	assert!(rig.sink().hand_over(&mut almost_full));

	assert!(!rig.say());
	assert!(!rig.say());

	assert_eq!(rig.kept_samples(), MAX_SAMPLES);
}

async fn full_rig() -> Rig {
	let rig = Rig::new();
	rig.record(A).await;
	rig.pong_for(A, Duration::from_secs(66)).await;
	assert_eq!(rig.said().last(), Some(&VoiceEvent::Limit));
	rig
}

#[tokio::test(start_paused = true)]
async fn a_full_recording_waits_for_hours_without_asking_the_page() {
	let rig = full_rig().await;
	let said = rig.said();
	let asked = rig.main_thread.asked();

	sleep(Duration::from_secs(6 * 60 * 60)).await;

	assert_eq!(rig.said(), said);
	assert_eq!(rig.main_thread.asked(), asked);
	assert_eq!(rig.wiped(), 0);
	assert_eq!(rig.recorder.pong(A, true), Standing::Full);
	assert!(rig.recorder.finish(A).await.is_some());
	assert!(rig.recorder.claim(A).is_some());
}

#[tokio::test(start_paused = true)]
async fn the_microphone_is_closed_before_the_page_hears_of_the_limit() {
	let rig = full_rig().await;

	assert_eq!(rig.closes_at_limit(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_full_recording_waits_while_the_main_thread_and_the_mac_sleep() {
	let rig = full_rig().await;

	rig.main_thread.block();
	rig.wall_clock
		.sleep_through(Duration::from_secs(8 * 60 * 60));
	tokio::time::advance(Duration::from_secs(60)).await;
	rig.settle().await;

	assert_eq!(rig.closing_words(), []);
	assert!(rig.recorder.finish(A).await.is_some());
}

#[tokio::test(start_paused = true)]
async fn a_page_learns_from_its_answer_that_the_recording_is_full() {
	let rig = Rig::new();
	rig.record(A).await;
	assert_eq!(rig.recorder.pong(A, true), Standing::Recording);

	rig.pong_for(A, Duration::from_secs(66)).await;
	assert_eq!(rig.recorder.pong(A, true), Standing::Full);

	rig.recorder.cancel(A);
	assert_eq!(rig.recorder.pong(A, true), Standing::Over);
}

#[tokio::test(start_paused = true)]
async fn a_full_recording_that_is_discarded_is_wiped() {
	let canceled = full_rig().await;
	canceled.recorder.cancel(A);
	canceled.settle().await;
	assert_nothing_is_kept(&canceled);
	assert!(canceled.recorder.finish(A).await.is_none());

	for reason in [EndReason::Closed, EndReason::SignedOut] {
		let rig = full_rig().await;
		rig.recorder.end_all(reason);
		assert_ended(&rig, reason).await;
	}

	for account in [None, signed_in("7")] {
		let rig = full_rig().await;
		rig.sessions.send_replace(account);
		assert_ended(&rig, EndReason::SignedOut).await;
	}

	let dropped = full_rig().await;
	assert_eq!(dropped.recorder.pong(A, false), Standing::Over);
	assert_ended(&dropped, EndReason::Hidden).await;
}

#[tokio::test(start_paused = true)]
async fn a_lost_device_does_not_take_a_full_recording_with_it() {
	let rig = Rig::new();
	rig.record(A).await;
	rig.pong_for(A, Duration::from_secs(66)).await;

	rig.fail(CaptureFailure::DeviceLost);
	rig.settle().await;

	assert_eq!(rig.closing_words(), []);
	assert!(rig.recorder.finish(A).await.is_some());
}

#[tokio::test(start_paused = true)]
async fn hiding_the_app_spares_a_full_recording() {
	let rig = full_rig().await;

	rig.fail(CaptureFailure::Hidden);
	rig.recorder.end_all(EndReason::Hidden);
	rig.settle().await;

	assert_eq!(rig.closing_words(), []);
	assert!(rig.recorder.finish(A).await.is_some());
}

async fn finished_rig() -> Rig {
	let rig = Rig::new();
	rig.record(A).await;
	sleep(10 * BUFFER).await;
	assert!(rig.recorder.finish(A).await.is_some());
	rig
}

#[tokio::test(start_paused = true)]
async fn a_recording_nobody_uploads_expires() {
	let rig = finished_rig().await;
	sleep(UNSENT_LIFETIME - Duration::from_secs(1)).await;
	assert_eq!(rig.recorder.0.desk().recordings.len(), 1);

	sleep(Duration::from_secs(2)).await;

	assert!(rig.recorder.0.desk().recordings.is_empty());
	assert!(rig.recorder.claim(A).is_none());
}

#[tokio::test(start_paused = true)]
async fn a_finished_recording_outlives_its_session_and_its_supervisor() {
	let rig = finished_rig().await;
	sleep(PAGE_DEADLINE + Duration::from_secs(5)).await;

	assert_eq!(rig.closing_words(), []);
	assert_eq!(rig.recorder.pong(A, true), Standing::Over);
	assert!(rig.recorder.claim(A).is_some());
}

#[tokio::test(start_paused = true)]
async fn an_unsent_recording_is_wiped_with_the_account_or_the_page() {
	for reason in EndReason::ALL {
		let rig = finished_rig().await;

		rig.recorder.end_all(reason);

		assert_eq!(
			rig.recorder.claim(A).is_none(),
			matches!(reason, EndReason::SignedOut | EndReason::Closed),
			"{reason:?}"
		);
	}
}

#[tokio::test(start_paused = true)]
async fn an_unsent_recording_is_wiped_when_its_author_is_signed_out() {
	for session in [None, signed_in("7")] {
		let rig = finished_rig().await;
		rig.settle().await;
		assert_eq!(rig.recorder.0.desk().recordings.len(), 1);

		rig.sessions.send_replace(session);
		rig.settle().await;

		assert!(rig.recorder.0.desk().recordings.is_empty());
	}
}

#[tokio::test(start_paused = true)]
async fn canceling_a_finished_recording_wipes_it() {
	let rig = finished_rig().await;

	rig.recorder.cancel(B);
	assert_eq!(rig.recorder.0.desk().recordings.len(), 1);
	rig.recorder.cancel(A);

	assert!(rig.recorder.claim(A).is_none());
}

#[tokio::test(start_paused = true)]
async fn a_recording_is_uploaded_one_at_a_time() {
	let rig = finished_rig().await;

	let claim = rig.recorder.claim(A);

	assert!(claim.is_some());
	assert!(rig.recorder.claim(A).is_none());
	drop(claim);
	assert!(rig.recorder.claim(A).is_some());
}

#[tokio::test(start_paused = true)]
async fn a_delivered_recording_is_wiped() {
	let rig = finished_rig().await;
	let claim = rig.recorder.claim(A).expect("claim");

	rig.recorder.delivered(A);

	assert!(rig.recorder.0.desk().recordings.is_empty());
	assert_eq!(Arc::strong_count(&claim.recording.bytes), 1);
	drop(claim);
	assert!(rig.recorder.claim(A).is_none());
}

#[tokio::test(start_paused = true)]
async fn a_recording_whose_upload_failed_is_kept_for_a_retry() {
	let rig = finished_rig().await;
	drop(rig.recorder.claim(A));

	sleep(UNSENT_LIFETIME + Duration::from_secs(1)).await;

	assert!(rig.recorder.claim(A).is_some());
}

#[tokio::test(start_paused = true)]
async fn a_recording_kept_for_a_retry_is_wiped_when_its_author_is_signed_out() {
	for session in [None, signed_in("7")] {
		let rig = finished_rig().await;
		drop(rig.recorder.claim(A));
		sleep(UNSENT_LIFETIME + Duration::from_secs(1)).await;

		rig.sessions.send_replace(session);
		rig.settle().await;

		assert!(rig.recorder.0.desk().recordings.is_empty());
	}
}

#[tokio::test(start_paused = true)]
async fn an_unknown_attempt_has_nothing_to_upload() {
	let rig = finished_rig().await;

	assert!(rig.recorder.claim(B).is_none());
	assert!(rig.recorder.claim("").is_none());
}

async fn is_aborted(claim: &Claim) -> bool {
	timeout(Duration::from_secs(1), claim.ticket.aborted())
		.await
		.is_ok()
}

#[tokio::test(start_paused = true)]
async fn an_upload_is_aborted_by_a_sign_out_and_by_a_page_that_is_gone() {
	for reason in EndReason::ALL {
		let rig = finished_rig().await;
		let claim = rig.recorder.claim(A).expect("claim");

		rig.recorder.end_all(reason);

		assert_eq!(
			is_aborted(&claim).await,
			matches!(reason, EndReason::SignedOut | EndReason::Closed),
			"{reason:?}"
		);
	}
}

#[tokio::test(start_paused = true)]
async fn an_upload_is_aborted_by_its_own_cancel_only() {
	let rig = finished_rig().await;
	let claim = rig.recorder.claim(A).expect("claim");

	rig.recorder.cancel(B);
	assert!(!is_aborted(&claim).await);
	rig.recorder.cancel(A);

	assert!(is_aborted(&claim).await);
}

#[tokio::test(start_paused = true)]
async fn an_upload_that_is_over_is_forgotten() {
	let rig = finished_rig().await;
	let claim = rig.recorder.claim(A).expect("claim");
	assert_eq!(rig.recorder.0.desk().uploads.len(), 1);

	drop(claim);

	assert!(rig.recorder.0.desk().uploads.is_empty());
}

#[tokio::test(start_paused = true)]
async fn canceled_attempts_are_remembered_within_bounds() {
	let rig = Rig::new();
	for attempt in 0..2 * REMEMBERED_ATTEMPTS {
		rig.recorder.cancel(&attempt.to_string());
	}

	assert_eq!(rig.recorder.0.desk().attempts.len(), REMEMBERED_ATTEMPTS);
	let newest = (2 * REMEMBERED_ATTEMPTS - 1).to_string();
	assert_eq!(rig.start(&newest).await, refused(Refusal::Canceled));
}

#[tokio::test(start_paused = true)]
async fn a_poisoned_lock_still_ends_the_session() {
	let rig = Arc::new(Rig::new());
	rig.record(A).await;
	rig.settle().await;
	let poisoner = rig.clone();
	assert!(std::thread::spawn(move || {
		let _desk = poisoner.recorder.0.desk.lock().unwrap();
		panic!("poisoned");
	})
	.join()
	.is_err());

	rig.recorder.end_all(EndReason::SignedOut);

	assert_ended(&rig, EndReason::SignedOut).await;
}

#[tokio::test(start_paused = true)]
async fn a_supervisor_that_dies_takes_the_session_with_it() {
	let rig = Rig::new();
	let events = rig.events.clone();
	let mut request = rig.request(A);
	request.events = Arc::new(move |event| {
		assert_ne!(event, VoiceEvent::Ping, "supervisor bug");
		events.lock().expect("events").push(event);
	});
	rig.recorder.expect(A);
	assert_eq!(rig.recorder.start(request).await, StartOutcome::Ready);
	assert!(rig.begin(A));
	rig.keep_talking();

	sleep(2 * PING_EVERY).await;

	assert_ended(&rig, EndReason::Failed).await;
}

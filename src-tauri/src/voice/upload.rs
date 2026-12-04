use std::future::Future;
use std::sync::Arc;

use grindr::Bytes;
use tokio::sync::watch;
use zeroize::Zeroizing;

use super::recorder::{Claim, VoiceRecorder};
use crate::error::{AppError, MediaError};
use crate::upload::file::{signed_in_as, unless_session_changes, Race};

pub(super) const CONTENT_TYPE: &str = "audio/aac";

fn upload_path(duration_ms: u64) -> String {
	format!("/v5/chat/media/upload?length={duration_ms}&takenOnGrindr=false")
}

pub(super) struct Outgoing {
	pub path: String,
	pub body: Bytes,
}

struct Lent(Arc<Zeroizing<Vec<u8>>>);

impl AsRef<[u8]> for Lent {
	fn as_ref(&self) -> &[u8] {
		self.0.as_slice()
	}
}

pub(super) fn claim(
	recorder: &VoiceRecorder,
	attempt: &str,
) -> Result<Claim, AppError> {
	recorder
		.claim(attempt)
		.ok_or_else(|| MediaError::VoiceMessageGone.into())
}

pub(super) async fn upload<T, Send: Future<Output = T>>(
	claim: Claim,
	mut sessions: watch::Receiver<Option<grindr::Session>>,
	send: impl FnOnce(Outgoing) -> Send,
) -> Result<T, AppError> {
	let Claim { recording, ticket } = claim;
	if !signed_in_as(&sessions.borrow(), &recording.profile_id) {
		return Err(AppError::SessionCleared);
	}
	let sending = send(Outgoing {
		path: upload_path(recording.duration_ms),
		body: Bytes::from_owner(Lent(recording.bytes)),
	});
	tokio::select! {
		biased;
		() = ticket.aborted() => Err(MediaError::VoiceMessageGone.into()),
		sent = unless_session_changes(Race {
			sessions: &mut sessions,
			profile_id: &recording.profile_id,
			send: sending,
		}) => sent,
	}
}

#[cfg(test)]
mod tests {
	use std::sync::{Arc, Mutex, Weak};

	use super::*;
	use crate::voice::test_support::{signed_in, Rig, PROFILE};
	use crate::voice::EndReason;

	const A: &str = "attempt-a";

	async fn finished_rig() -> Rig {
		let rig = Rig::new();
		rig.record(A).await;
		tokio::time::sleep(std::time::Duration::from_secs(1)).await;
		assert!(rig.recorder.finish(A).await.is_some());
		rig
	}

	#[derive(Clone, Default)]
	struct Wire(Arc<Mutex<Option<Weak<Bytes>>>>);

	impl Wire {
		fn never_answers(
			self,
			outgoing: Outgoing,
		) -> impl Future<Output = u8> + Send {
			let body = Arc::new(outgoing.body);
			*self.0.lock().expect("wire") = Some(Arc::downgrade(&body));
			async move {
				std::future::pending::<()>().await;
				drop(body);
				0
			}
		}

		fn holds_audio(&self) -> bool {
			self.0
				.lock()
				.expect("wire")
				.as_ref()
				.is_some_and(|body| body.strong_count() > 0)
		}
	}

	#[test]
	fn the_length_is_part_of_the_path() {
		assert_eq!(
			upload_path(1_234),
			"/v5/chat/media/upload?length=1234&takenOnGrindr=false"
		);
	}

	#[tokio::test(start_paused = true)]
	async fn an_unknown_attempt_is_an_error() {
		let rig = Rig::new();

		let refused = claim(&rig.recorder, A).err().expect("refused");

		assert!(matches!(
			refused,
			AppError::Media(MediaError::VoiceMessageGone)
		));
	}

	#[tokio::test(start_paused = true)]
	async fn the_encoded_bytes_are_sent_as_they_are() {
		let rig = finished_rig().await;
		let claim = claim(&rig.recorder, A).expect("claim");

		let sent = upload(claim, rig.sessions.subscribe(), |outgoing| {
			std::future::ready((outgoing.path, outgoing.body.to_vec()))
		})
		.await
		.expect("sent");

		assert_eq!(
			sent,
			(
				"/v5/chat/media/upload?length=1000&takenOnGrindr=false"
					.to_owned(),
				vec![7; 3]
			)
		);
	}

	#[tokio::test(start_paused = true)]
	async fn another_account_never_uploads_the_recording() {
		let rig = finished_rig().await;
		let claim = claim(&rig.recorder, A).expect("claim");
		rig.sessions.send_replace(signed_in("7"));
		let wire = Wire::default();

		let refused = upload(claim, rig.sessions.subscribe(), |outgoing| {
			wire.clone().never_answers(outgoing)
		})
		.await;

		assert!(matches!(refused, Err(AppError::SessionCleared)));
		assert!(wire.0.lock().expect("wire").is_none());
	}

	async fn abort_midway(
		abort: impl FnOnce(&Rig),
	) -> (Result<u8, AppError>, Wire) {
		let rig = finished_rig().await;
		let claim = claim(&rig.recorder, A).expect("claim");
		let wire = Wire::default();
		let uploading = tokio::spawn({
			let wire = wire.clone();
			let sessions = rig.sessions.subscribe();
			upload(claim, sessions, |outgoing| wire.never_answers(outgoing))
		});
		rig.settle().await;
		assert!(wire.holds_audio());
		assert!(!uploading.is_finished());

		abort(&rig);

		(uploading.await.expect("upload"), wire)
	}

	#[tokio::test(start_paused = true)]
	async fn signing_out_aborts_the_upload_and_wipes_the_bytes() {
		let (aborted, wire) = abort_midway(|rig| {
			rig.sessions.send_replace(None);
		})
		.await;

		assert!(matches!(aborted, Err(AppError::SessionCleared)));
		assert!(!wire.holds_audio());
	}

	#[tokio::test(start_paused = true)]
	async fn signing_out_and_back_in_still_aborts_the_upload() {
		let (aborted, wire) = abort_midway(|rig| {
			rig.recorder.end_all(EndReason::SignedOut);
			rig.sessions.send_replace(None);
			rig.sessions.send_replace(signed_in(PROFILE));
		})
		.await;

		assert!(aborted.is_err());
		assert!(!wire.holds_audio());
	}

	#[tokio::test(start_paused = true)]
	async fn canceling_aborts_the_upload_and_wipes_the_bytes() {
		let (aborted, wire) = abort_midway(|rig| rig.recorder.cancel(A)).await;

		assert!(matches!(
			aborted,
			Err(AppError::Media(MediaError::VoiceMessageGone))
		));
		assert!(!wire.holds_audio());
	}
}

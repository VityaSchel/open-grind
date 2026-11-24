use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use super::*;

const PROFILE: &str = "42";

fn session(profile_id: &str) -> Option<grindr::Session> {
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

struct Flag(Arc<AtomicBool>);

impl Drop for Flag {
	fn drop(&mut self) {
		self.0.store(true, Ordering::SeqCst);
	}
}

fn never_answered() -> (Arc<AtomicBool>, impl Future<Output = Option<u16>>) {
	let cancelled = Arc::new(AtomicBool::new(false));
	let flag = Flag(cancelled.clone());
	(cancelled, async move {
		let _flag = flag;
		pending::<Option<u16>>().await
	})
}

fn changing(
	to: Option<grindr::Session>,
) -> (watch::Sender<Option<grindr::Session>>, Sessions) {
	let (sender, sessions) = watch::channel(session(PROFILE));
	let changer = sender.clone();
	tokio::spawn(async move {
		tokio::time::sleep(Duration::from_secs(5)).await;
		changer.send_replace(to);
	});
	(sender, sessions)
}

#[tokio::test(start_paused = true)]
async fn an_answer_settles_the_call_it_belongs_to() {
	let (_sender, sessions) = watch::channel(session(PROFILE));
	for (call, status, expected) in [
		(Call::Unregister, Some(204), Outcome::Done),
		(Call::Unregister, Some(404), Outcome::Done),
		(Call::Unregister, Some(500), Outcome::Retry),
		(Call::Unregister, None, Outcome::Retry),
		(Call::Register, Some(204), Outcome::Done),
		(Call::Register, Some(404), Outcome::Retry),
		(Call::Register, None, Outcome::Retry),
	] {
		assert_eq!(
			settle(call, sessions.clone(), PROFILE, async { status }).await,
			expected,
			"{call:?} {status:?}"
		);
	}
}

#[tokio::test(start_paused = true)]
async fn a_slow_delete_runs_to_its_end_so_a_session_refresh_is_never_cut() {
	let (_sender, sessions) = watch::channel(session(PROFILE));
	let outcome = settle(Call::Unregister, sessions, PROFILE, async {
		tokio::time::sleep(Duration::from_secs(600)).await;
		Some(204)
	})
	.await;
	assert_eq!(outcome, Outcome::Done);
}

#[tokio::test(start_paused = true)]
async fn an_account_change_or_sign_out_cancels_a_delete_in_flight() {
	for to in [session("43"), None] {
		let (_sender, sessions) = changing(to);
		let (cancelled, answered) = never_answered();
		let started = tokio::time::Instant::now();
		let outcome =
			settle(Call::Unregister, sessions, PROFILE, answered).await;
		assert_eq!(outcome, Outcome::Refused);
		assert_eq!(started.elapsed(), Duration::from_secs(5));
		assert!(cancelled.load(Ordering::SeqCst), "the request kept running");
	}
}

#[tokio::test(start_paused = true)]
async fn a_delete_for_another_account_is_never_sent() {
	for signed_in in [session("43"), None] {
		let (_sender, sessions) = watch::channel(signed_in);
		let sent = Arc::new(AtomicBool::new(false));
		let sending = sent.clone();
		let answered = async move {
			sending.store(true, Ordering::SeqCst);
			Some(204)
		};
		let outcome =
			settle(Call::Unregister, sessions, PROFILE, answered).await;
		assert_eq!(outcome, Outcome::Refused);
		assert!(!sent.load(Ordering::SeqCst), "the delete was sent");
	}
}

#[tokio::test(start_paused = true)]
async fn a_refreshed_session_of_the_same_account_does_not_cancel_a_delete() {
	let (_sender, sessions) = changing(session(PROFILE));
	let outcome = settle(Call::Unregister, sessions, PROFILE, async {
		tokio::time::sleep(Duration::from_secs(10)).await;
		Some(204)
	})
	.await;
	assert_eq!(outcome, Outcome::Done);
}

#[tokio::test(start_paused = true)]
async fn a_client_that_went_away_does_not_cancel_a_delete() {
	let (sender, sessions) = watch::channel(session(PROFILE));
	drop(sender);
	let outcome = settle(Call::Unregister, sessions, PROFILE, async {
		tokio::time::sleep(Duration::from_secs(1)).await;
		Some(204)
	})
	.await;
	assert_eq!(outcome, Outcome::Done);
}

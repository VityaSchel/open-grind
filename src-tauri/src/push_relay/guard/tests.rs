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

async fn not_withdrawn() -> Option<u16> {
	panic!("a withdrawal was sent")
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
		(TokenCall::Unregister, Some(204), Outcome::Done),
		(TokenCall::Unregister, Some(404), Outcome::Done),
		(TokenCall::Unregister, Some(500), Outcome::Retry),
		(TokenCall::Unregister, None, Outcome::Retry),
		(TokenCall::Register, Some(204), Outcome::Done),
		(TokenCall::Register, Some(404), Outcome::Retry),
		(TokenCall::Register, None, Outcome::Retry),
	] {
		assert_eq!(
			settle(
				call,
				sessions.clone(),
				PROFILE,
				async { status },
				not_withdrawn()
			)
			.await,
			expected,
			"{call:?} {status:?}"
		);
	}
}

#[tokio::test(start_paused = true)]
async fn a_slow_delete_runs_to_its_end_so_a_session_refresh_is_never_cut() {
	let (_sender, sessions) = watch::channel(session(PROFILE));
	let outcome = settle(
		TokenCall::Unregister,
		sessions,
		PROFILE,
		async {
			tokio::time::sleep(Duration::from_secs(600)).await;
			Some(204)
		},
		not_withdrawn(),
	)
	.await;
	assert_eq!(outcome, Outcome::Done);
}

#[tokio::test(start_paused = true)]
async fn an_account_change_or_sign_out_cancels_a_delete_in_flight() {
	for to in [session("43"), None] {
		let (_sender, sessions) = changing(to);
		let (cancelled, answered) = never_answered();
		let started = tokio::time::Instant::now();
		let outcome = settle(
			TokenCall::Unregister,
			sessions,
			PROFILE,
			answered,
			not_withdrawn(),
		)
		.await;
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
		let outcome = settle(
			TokenCall::Unregister,
			sessions,
			PROFILE,
			answered,
			not_withdrawn(),
		)
		.await;
		assert_eq!(outcome, Outcome::Refused);
		assert!(!sent.load(Ordering::SeqCst), "the delete was sent");
	}
}

#[tokio::test(start_paused = true)]
async fn a_refreshed_session_of_the_same_account_does_not_cancel_a_delete() {
	let (_sender, sessions) = changing(session(PROFILE));
	let outcome = settle(
		TokenCall::Unregister,
		sessions,
		PROFILE,
		async {
			tokio::time::sleep(Duration::from_secs(10)).await;
			Some(204)
		},
		not_withdrawn(),
	)
	.await;
	assert_eq!(outcome, Outcome::Done);
}

#[tokio::test(start_paused = true)]
async fn a_client_that_went_away_does_not_cancel_a_delete() {
	let (sender, sessions) = watch::channel(session(PROFILE));
	drop(sender);
	let outcome = settle(
		TokenCall::Unregister,
		sessions,
		PROFILE,
		async {
			tokio::time::sleep(Duration::from_secs(1)).await;
			Some(204)
		},
		not_withdrawn(),
	)
	.await;
	assert_eq!(outcome, Outcome::Done);
}

fn registration_switching(
	to: Option<grindr::Session>,
	status: u16,
) -> (Sessions, impl Future<Output = Option<u16>>) {
	let (sender, sessions) = watch::channel(session(PROFILE));
	(sessions, async move {
		tokio::time::sleep(Duration::from_secs(5)).await;
		sender.send_replace(to);
		Some(status)
	})
}

fn recorded_withdrawal(
	status: Option<u16>,
) -> (Arc<AtomicBool>, impl Future<Output = Option<u16>>) {
	let sent = Arc::new(AtomicBool::new(false));
	let sending = sent.clone();
	(sent, async move {
		sending.store(true, Ordering::SeqCst);
		status
	})
}

#[tokio::test(start_paused = true)]
async fn a_registration_that_lands_after_an_account_change_is_refused_and_withdrawn(
) {
	for withdrawal in [Some(204), Some(404), Some(500), None] {
		let (sessions, answered) = registration_switching(session("43"), 201);
		let (sent, withdraw) = recorded_withdrawal(withdrawal);
		let outcome =
			settle(TokenCall::Register, sessions, PROFILE, answered, withdraw)
				.await;
		assert_eq!(outcome, Outcome::Refused, "{withdrawal:?}");
		assert!(sent.load(Ordering::SeqCst), "nothing was withdrawn");
	}
}

#[tokio::test(start_paused = true)]
async fn a_registration_that_lands_after_a_sign_out_is_refused_with_nothing_to_withdraw_under(
) {
	let (sessions, answered) = registration_switching(None, 201);
	let outcome = settle(
		TokenCall::Register,
		sessions,
		PROFILE,
		answered,
		not_withdrawn(),
	)
	.await;
	assert_eq!(outcome, Outcome::Refused);
}

#[tokio::test(start_paused = true)]
async fn a_registration_for_the_same_account_is_accepted_and_nothing_is_withdrawn(
) {
	let (_sender, untouched) = watch::channel(session(PROFILE));
	let outcome = settle(
		TokenCall::Register,
		untouched,
		PROFILE,
		async { Some(201) },
		not_withdrawn(),
	)
	.await;
	assert_eq!(outcome, Outcome::Done);
	let (refreshed, answered) = registration_switching(session(PROFILE), 201);
	let outcome = settle(
		TokenCall::Register,
		refreshed,
		PROFILE,
		answered,
		not_withdrawn(),
	)
	.await;
	assert_eq!(outcome, Outcome::Done);
}

#[tokio::test(start_paused = true)]
async fn a_registration_that_failed_after_an_account_change_withdraws_nothing()
{
	for status in [404, 500] {
		let (sessions, answered) =
			registration_switching(session("43"), status);
		let outcome = settle(
			TokenCall::Register,
			sessions,
			PROFILE,
			answered,
			not_withdrawn(),
		)
		.await;
		assert_eq!(outcome, Outcome::Retry, "{status}");
	}
}

#[tokio::test(start_paused = true)]
async fn a_delete_answered_after_an_account_change_is_refused() {
	let (_sender, sessions) = changing(session("43"));
	let outcome = settle(
		TokenCall::Unregister,
		sessions,
		PROFILE,
		async {
			tokio::time::sleep(Duration::from_secs(10)).await;
			Some(204)
		},
		not_withdrawn(),
	)
	.await;
	assert_eq!(outcome, Outcome::Refused);
}

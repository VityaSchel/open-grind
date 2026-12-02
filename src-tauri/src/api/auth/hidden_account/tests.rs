use std::sync::{Arc, Mutex};

use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
use tauri::Listener;

use super::*;

type Log = Arc<Mutex<Vec<String>>>;

fn app() -> tauri::App<MockRuntime> {
	mock_builder()
		.manage(HiddenAccountRequests::default())
		.build(mock_context(noop_assets()))
		.expect("mock app")
}

fn client(profile_id: Option<&str>) -> grindr::GrindrClient {
	let session = profile_id.map(|profile_id| grindr::Session {
		credentials: grindr::Credentials {
			email: "user@example.com".to_owned(),
			profile_id: Some(profile_id.to_owned()),
			auth_token: "auth-token".to_owned(),
			kind: grindr::SessionKind::Email,
			third_party_user_id: None,
		},
		token: None,
	});
	grindr::GrindrClient::new(grindr::DeviceInfo::generate(), session)
		.expect("client")
}

struct Answer {
	after: Duration,
	id_offset: u64,
}

const AT_ONCE: Option<Answer> = Some(Answer {
	after: Duration::ZERO,
	id_offset: 0,
});

fn frontend(
	app: &tauri::App<MockRuntime>,
	client: &grindr::GrindrClient,
	answer: impl Fn(&str) -> Option<Answer> + Send + 'static,
) -> Log {
	let log = Log::default();
	let seen = log.clone();
	let handle = app.handle().clone();
	let sessions = client.session_receiver();
	app.listen(REQUEST_EVENT, move |event| {
		let request: serde_json::Value =
			serde_json::from_str(event.payload()).unwrap();
		let phase = request["phase"].as_str().unwrap().to_owned();
		let session = if sessions.borrow().is_some() {
			"signed in"
		} else {
			"signed out"
		};
		seen.lock()
			.unwrap()
			.push(format!("{phase} {session} {}ms", request["remainingMs"]));
		let Some(Answer { after, id_offset }) = answer(&phase) else {
			return;
		};
		let id = request["id"].as_u64().unwrap() - id_offset;
		let handle = handle.clone();
		tokio::spawn(async move {
			tokio::time::sleep(after).await;
			hidden_account_released(handle.state(), id);
		});
	});
	log
}

async fn sign_in_over(
	app: &tauri::App<MockRuntime>,
	client: &grindr::GrindrClient,
	log: &Log,
	end_fails: bool,
) -> (Duration, Result<(), AppError>) {
	let started = Instant::now();
	let result =
		end_hidden_session(app.handle(), client, move |_| async move {
			log.lock().unwrap().push("end".to_owned());
			if end_fails {
				return Err(AppError::Http("no device".to_owned()));
			}
			client.sign_out().await;
			Ok(())
		})
		.await;
	(started.elapsed(), result)
}

fn entries(log: &Log) -> Vec<String> {
	log.lock().unwrap().clone()
}

#[tokio::test(start_paused = true)]
async fn a_first_sign_in_asks_the_frontend_nothing() {
	let app = app();
	let client = client(None);
	let log = frontend(&app, &client, |_| AT_ONCE);

	let (took, result) = sign_in_over(&app, &client, &log, false).await;

	assert!(result.is_ok());
	assert_eq!(took, Duration::ZERO);
	assert!(entries(&log).is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_old_account_releases_while_its_session_works_and_clears_after_it_ends(
) {
	let app = app();
	let client = client(Some("101"));
	let log = frontend(&app, &client, |_| AT_ONCE);

	let (took, result) = sign_in_over(&app, &client, &log, false).await;

	assert!(result.is_ok());
	assert_eq!(took, Duration::ZERO);
	assert_eq!(
		entries(&log),
		[
			"release signed in 15000ms",
			"end",
			"clear signed out 20000ms"
		]
	);
}

#[tokio::test(start_paused = true)]
async fn a_sign_in_after_the_old_session_ended_asks_the_frontend_nothing_again()
{
	let app = app();
	let client = client(Some("101"));
	let log = frontend(&app, &client, |_| AT_ONCE);
	sign_in_over(&app, &client, &log, false).await.1.unwrap();
	log.lock().unwrap().clear();

	let (took, result) = sign_in_over(&app, &client, &log, false).await;

	assert!(result.is_ok());
	assert_eq!(took, Duration::ZERO);
	assert!(entries(&log).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_frontend_that_never_answers_holds_the_sign_in_for_twenty_seconds_at_most(
) {
	let app = app();
	let client = client(Some("101"));
	let log = frontend(&app, &client, |_| None);

	let (took, result) = sign_in_over(&app, &client, &log, false).await;

	assert!(result.is_ok());
	assert_eq!(took, Duration::from_secs(20));
	assert_eq!(
		entries(&log),
		[
			"release signed in 15000ms",
			"end",
			"clear signed out 5000ms"
		]
	);
	assert!(client.session_receiver().borrow().is_none());
}

#[tokio::test(start_paused = true)]
async fn a_release_that_never_answers_leaves_time_to_clear_the_old_account() {
	let app = app();
	let client = client(Some("101"));
	let log = frontend(&app, &client, |phase| match phase {
		"clear" => AT_ONCE,
		_ => None,
	});

	let (took, result) = sign_in_over(&app, &client, &log, false).await;

	assert!(result.is_ok());
	assert_eq!(took, Duration::from_secs(15));
	assert_eq!(
		entries(&log),
		[
			"release signed in 15000ms",
			"end",
			"clear signed out 5000ms"
		]
	);
}

#[tokio::test(start_paused = true)]
async fn both_phases_share_one_twenty_second_limit() {
	let app = app();
	let client = client(Some("101"));
	let log = frontend(&app, &client, |phase| {
		(phase == "release").then_some(Answer {
			after: Duration::from_secs(12),
			id_offset: 0,
		})
	});

	let (took, result) = sign_in_over(&app, &client, &log, false).await;

	assert!(result.is_ok());
	assert_eq!(took, Duration::from_secs(20));
	assert_eq!(
		entries(&log),
		[
			"release signed in 15000ms",
			"end",
			"clear signed out 8000ms"
		]
	);
}

#[tokio::test(start_paused = true)]
async fn a_late_answer_to_an_earlier_request_does_not_answer_the_next_one() {
	let app = app();
	let client = client(Some("101"));
	let log = frontend(&app, &client, |phase| match phase {
		"release" => AT_ONCE,
		_ => Some(Answer {
			after: Duration::ZERO,
			id_offset: 1,
		}),
	});

	let (took, _) = sign_in_over(&app, &client, &log, false).await;

	assert_eq!(took, Duration::from_secs(20));
}

#[tokio::test(start_paused = true)]
async fn a_session_that_fails_to_end_still_clears_the_old_account_and_fails_the_sign_in(
) {
	let app = app();
	let client = client(Some("101"));
	let log = frontend(&app, &client, |_| AT_ONCE);

	let (_, result) = sign_in_over(&app, &client, &log, true).await;

	assert!(matches!(result, Err(AppError::Http(_))));
	assert_eq!(
		entries(&log),
		[
			"release signed in 15000ms",
			"end",
			"clear signed in 20000ms"
		]
	);
}

#[tokio::test(start_paused = true)]
async fn a_session_without_a_numeric_profile_is_released_like_any_other() {
	let app = app();
	let client = client(Some("not-a-number"));
	let log = frontend(&app, &client, |_| AT_ONCE);

	let (_, result) = sign_in_over(&app, &client, &log, false).await;

	assert!(result.is_ok());
	assert_eq!(entries(&log).len(), 3);
}

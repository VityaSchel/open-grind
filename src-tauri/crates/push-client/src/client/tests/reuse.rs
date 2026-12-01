use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::time::sleep;

use super::{
	answering, api, checked, holds_a_connection, looking_up, official_server,
	on, record, subscription, trace, CALL,
};
use crate::client::PushClient;
use crate::test_support::{
	now, official_client, Answer, Attesting, Identity, MockServer, ServerLeaf,
	DAY, DIGEST,
};

async fn cancelled_once_seen(
	client: &PushClient,
	server: &MockServer,
	requests: usize,
) {
	let record = record();
	let arrived = async {
		while server.seen().len() < requests {
			sleep(Duration::from_millis(5)).await;
		}
	};
	tokio::select! {
		outcome = client.lookup(looking_up(&record)) => panic!("{outcome:?}"),
		() = arrived => {}
	}
}

#[tokio::test]
async fn a_cancelled_call_drops_its_connection_wherever_it_was_stopped() {
	for (at, path) in CALL.into_iter().enumerate() {
		let server = MockServer::start(
			vec![Identity::official(), Identity::official()],
			answering(path, Answer::never(), |seen| seen.connection == 0),
		)
		.await;
		let client = official_client(&server.url(), &[DIGEST]);
		cancelled_once_seen(&client, &server, at + 1).await;
		assert!(!holds_a_connection(&client).await, "{path}");
		assert!(
			client.lookup(looking_up(&record())).await.outcome.is_ok(),
			"{path}"
		);
		assert_eq!(
			trace(&server),
			[on(0, &CALL[..=at]), on(1, &CALL)].concat()
		);
	}
}

#[tokio::test]
async fn a_call_cancelled_on_a_reused_connection_drops_it() {
	for (at, path) in CALL.into_iter().enumerate() {
		let stuck = Arc::new(AtomicBool::new(false));
		let withholding = stuck.clone();
		let server = MockServer::start(
			vec![Identity::official(), Identity::official()],
			answering(path, Answer::never(), move |seen| {
				seen.connection == 0 && withholding.load(Ordering::SeqCst)
			}),
		)
		.await;
		let client = official_client(&server.url(), &[DIGEST]);
		assert!(client.lookup(looking_up(&record())).await.outcome.is_ok());
		assert!(holds_a_connection(&client).await);
		stuck.store(true, Ordering::SeqCst);
		cancelled_once_seen(&client, &server, CALL.len() + at + 1).await;
		assert!(!holds_a_connection(&client).await, "{path}");
		assert!(
			client.lookup(looking_up(&record())).await.outcome.is_ok(),
			"{path}"
		);
		assert_eq!(
			trace(&server),
			[on(0, &CALL), on(0, &CALL[..=at]), on(1, &CALL)].concat()
		);
	}
}

#[tokio::test]
async fn concurrent_calls_each_follow_their_own_checks() {
	let server = official_server(Attesting::default(), api).await;
	let client = official_client(&server.url(), &[DIGEST]);
	let record = record();
	let subscription = subscription();
	let (looked_up, enrolled, unenrolled) = tokio::join!(
		client.lookup(looking_up(&record)),
		client.enroll(&subscription),
		client.unenroll(&record),
	);
	assert!(
		looked_up.outcome.is_ok() && enrolled.is_ok() && unenrolled.is_ok()
	);
	let paths = server.paths();
	let mut posts = Vec::new();
	for call in paths.chunks(4) {
		let post = call.last().unwrap();
		assert_eq!(call, checked(post));
		posts.push(post.as_str());
	}
	posts.sort();
	assert_eq!(posts, ["/v1/enroll", "/v1/lookup", "/v1/unenroll"]);
}

#[tokio::test]
async fn a_call_waiting_on_a_cancelled_one_still_follows_its_own_checks() {
	let server = MockServer::start(
		vec![Identity::official(), Identity::official()],
		answering("/v1/status", Answer::never(), |seen| seen.connection == 0),
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	let record = record();
	let ((), waiting) = tokio::join!(
		cancelled_once_seen(&client, &server, 3),
		client.lookup(looking_up(&record)),
	);
	assert!(waiting.outcome.is_ok());
	assert_eq!(trace(&server), [on(0, &CALL[..3]), on(1, &CALL)].concat());
}

async fn server_whose_first_certificate_is_valid(
	valid: (i64, i64),
) -> MockServer {
	let first = Identity::leaf(ServerLeaf {
		valid,
		..ServerLeaf::default()
	});
	let attesting = Attesting::default();
	MockServer::start(
		vec![first, Identity::official()],
		Arc::new(move |seen, spki| {
			attesting.answer(seen, spki).unwrap_or_else(|| api(seen))
		}),
	)
	.await
}

#[tokio::test]
async fn a_connection_is_not_reused_after_its_certificate_expires() {
	static SKEW: AtomicI64 = AtomicI64::new(0);
	let server =
		server_whose_first_certificate_is_valid((now() - DAY, now() + 60))
			.await;
	let client = official_client(&server.url(), &[DIGEST])
		.at(|| now() + SKEW.load(Ordering::SeqCst));
	assert!(client.lookup(looking_up(&record())).await.outcome.is_ok());
	assert!(client.lookup(looking_up(&record())).await.outcome.is_ok());
	SKEW.store(120, Ordering::SeqCst);
	assert!(client.lookup(looking_up(&record())).await.outcome.is_ok());
	assert_eq!(
		trace(&server),
		[on(0, &CALL), on(0, &CALL), on(1, &CALL)].concat()
	);
}

#[tokio::test]
async fn a_connection_is_not_reused_before_its_certificate_starts() {
	static SKEW: AtomicI64 = AtomicI64::new(0);
	let server =
		server_whose_first_certificate_is_valid((now() - 60, now() + DAY))
			.await;
	let client = official_client(&server.url(), &[DIGEST])
		.at(|| now() + SKEW.load(Ordering::SeqCst));
	assert!(client.lookup(looking_up(&record())).await.outcome.is_ok());
	assert!(client.lookup(looking_up(&record())).await.outcome.is_ok());
	SKEW.store(-120, Ordering::SeqCst);
	assert!(client.lookup(looking_up(&record())).await.outcome.is_ok());
	assert_eq!(
		trace(&server),
		[on(0, &CALL), on(0, &CALL), on(1, &CALL)].concat()
	);
}

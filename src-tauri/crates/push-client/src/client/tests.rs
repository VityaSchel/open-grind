use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use relay_protocol::{Credential, RelayKey};
use serde_json::json;
use tokio::time::timeout;

use super::PushClient;
#[cfg(feature = "e2e-root")]
use crate::config::CustomAnchors;
use crate::config::{Anchors, ServerConfig};
use crate::error::{
	Conflict, GateFailure, PushError, RequestFault, Transient,
	VerificationFailure,
};
#[cfg(feature = "e2e-root")]
use crate::test_support::local_ca;
use crate::test_support::{
	custom_anchors, custom_client, official_client, Answer, Attesting, Handler,
	Identity, MockServer, Seen, DIGEST, NEXT_DIGEST, RELAY_KEY, VAPID_KEY,
};
use crate::transport::Limits;
use crate::wire::{
	Confirm, Confirmation, Destination, Lookup, Record, Registration,
	Subscription, Update,
};

mod answering_keys;
mod compat_server;
mod kill_switch;
mod not_ready;
mod reuse;
mod rotation;

const ENDPOINT: &str = "https://ntfy.sh/upAbCdEf123456?up=1";
const P256DH: &str = "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
const AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";
const CODE: &str = "Zm9vYmFyYmF6cXV4cXV1dQ";
const FCM_TOKEN: &str = "fQ3x:APA91bH_token-value";
const CHECKS: [&str; 3] = ["/v1/attestation", "/v1/keys", "/v1/status"];
const CALL: [&str; 4] =
	["/v1/attestation", "/v1/keys", "/v1/status", "/v1/lookup"];
const WELL_UNDER_THE_DEFAULTS: Duration = Duration::from_secs(10);
const IMPATIENT: Limits = Limits {
	request: Duration::from_secs(2),
	..Limits::DEFAULT
};

fn subscription() -> Subscription {
	Subscription {
		to: Destination::WebPush(ENDPOINT.to_owned()),
		p256dh: P256DH.to_owned(),
		auth: AUTH.to_owned(),
	}
}

fn record() -> Record {
	Record {
		p256dh: P256DH.to_owned(),
		credential: Credential::Auth(AUTH.to_owned()),
	}
}

fn looking_up(record: &Record) -> Lookup<'_> {
	Lookup { record, app: None }
}

#[test]
fn the_client_and_its_calls_can_cross_threads() {
	fn shareable<T: Send + Sync>(_: &T) {}
	fn sendable<T: Send>(_: T) {}
	let client = official_client("https://localhost:1", &[DIGEST]);
	shareable(&client);
	sendable(client.keys());
	sendable(client.enroll(&subscription()));
	sendable(client.confirm(Confirm {
		subscription: &subscription(),
		code: CODE,
	}));
	sendable(client.lookup(looking_up(&record())));
	sendable(client.update(Update {
		current: &subscription(),
		new: &subscription(),
	}));
	sendable(client.unenroll(&record()));
}

fn json_answer(status: u16, body: serde_json::Value) -> Answer {
	Answer::new(status, body.to_string())
}

fn api(seen: &Seen) -> Answer {
	match seen.path.as_str() {
		"/v1/enroll" | "/v1/update" => Answer::new(202, ""),
		"/v1/confirm" => json_answer(201, json!({"fcmToken": FCM_TOKEN})),
		"/v1/lookup" => {
			json_answer(200, json!({"state": "ready", "fcmToken": FCM_TOKEN}))
		}
		"/v1/unenroll" => Answer::new(204, ""),
		_ => Answer::new(404, r#"{"error":"gone"}"#),
	}
}

async fn official_server(
	attesting: Attesting,
	posts: impl Fn(&Seen) -> Answer + Send + Sync + 'static,
) -> MockServer {
	MockServer::start(
		vec![Identity::official()],
		Arc::new(move |seen, spki| {
			attesting.answer(seen, spki).unwrap_or_else(|| posts(seen))
		}),
	)
	.await
}

fn trace(server: &MockServer) -> Vec<(usize, String)> {
	server
		.seen()
		.into_iter()
		.map(|seen| (seen.connection, seen.path))
		.collect()
}

fn on(connection: usize, paths: &[&str]) -> Vec<(usize, String)> {
	paths
		.iter()
		.map(|path| (connection, path.to_string()))
		.collect()
}

fn answering(
	path: &'static str,
	answer: Answer,
	applies: impl Fn(&Seen) -> bool + Send + Sync + 'static,
) -> Handler {
	let attesting = Attesting::default();
	Arc::new(move |seen, spki| {
		if seen.path == path && applies(seen) {
			answer.clone()
		} else {
			attesting.answer(seen, spki).unwrap_or_else(|| api(seen))
		}
	})
}

fn checked(path: &str) -> Vec<String> {
	CHECKS
		.iter()
		.chain([&path])
		.map(|path| path.to_string())
		.collect()
}

#[tokio::test]
async fn an_official_server_is_attested_before_its_keys_are_trusted() {
	let server = official_server(Attesting::default(), api).await;
	let client = official_client(&server.url(), &[DIGEST]);
	let keys = client.keys().await.unwrap();
	assert_eq!(keys.relay_key.hex(), RELAY_KEY);
	assert_eq!(keys.vapid_key.base64url(), VAPID_KEY);
	assert_eq!(server.paths(), CHECKS);
}

#[tokio::test]
async fn every_call_follows_the_checks_on_the_same_connection() {
	let server = official_server(Attesting::default(), api).await;
	let client = official_client(&server.url(), &[DIGEST]);
	let moved = Subscription {
		to: Destination::WebPush("https://ntfy.sh/upNew".to_owned()),
		..subscription()
	};

	client.enroll(&subscription()).await.unwrap();
	let confirmed = client
		.confirm(Confirm {
			subscription: &subscription(),
			code: CODE,
		})
		.await
		.unwrap();
	assert_eq!(confirmed, Confirmation::Token(FCM_TOKEN.to_owned()));
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome.unwrap(),
		Registration::Ready(FCM_TOKEN.to_owned())
	);
	client
		.update(Update {
			current: &subscription(),
			new: &moved,
		})
		.await
		.outcome
		.unwrap();
	client.unenroll(&record()).await.unwrap();

	let seen = server.seen();
	let expected: Vec<String> = [
		"/v1/enroll",
		"/v1/confirm",
		"/v1/lookup",
		"/v1/update",
		"/v1/unenroll",
	]
	.iter()
	.flat_map(|path| checked(path))
	.collect();
	assert_eq!(server.paths(), expected);
	assert!(seen.iter().all(|seen| seen.connection == 0));
	let posts: Vec<&Seen> =
		seen.iter().filter(|seen| seen.method == "POST").collect();
	assert_eq!(
		String::from_utf8_lossy(&posts[0].body),
		format!(
			r#"{{"to":{{"webpush":"{ENDPOINT}"}},"p256dh":"{P256DH}","auth":"{AUTH}"}}"#
		)
	);
	assert_eq!(
		String::from_utf8_lossy(&posts[4].body),
		format!(r#"{{"p256dh":"{P256DH}","auth":"{AUTH}"}}"#)
	);
	for seen in &seen {
		assert!(!seen.path.contains(AUTH) && !seen.path.contains("ntfy"));
		assert_eq!(seen.header("cache-control"), Some("no-store"));
	}
}

#[tokio::test]
async fn a_digest_in_the_compiled_list_passes() {
	let server = official_server(
		Attesting {
			digest: NEXT_DIGEST,
			..Attesting::default()
		},
		api,
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST, NEXT_DIGEST]);
	client.keys().await.unwrap();
	assert_eq!(server.paths(), CHECKS);
}

#[tokio::test]
async fn a_digest_missing_from_the_compiled_list_fails_before_any_other_request(
) {
	let server = official_server(
		Attesting {
			digest: NEXT_DIGEST,
			..Attesting::default()
		},
		api,
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(
		client.enroll(&subscription()).await,
		Err(VerificationFailure::DigestNotAllowed.into())
	);
	assert_eq!(server.paths(), ["/v1/attestation"]);
}

#[tokio::test]
async fn an_empty_compiled_list_fails_every_official_check() {
	let server = official_server(Attesting::default(), api).await;
	let client = official_client(&server.url(), &[]);
	assert_eq!(
		client.keys().await,
		Err(VerificationFailure::DigestNotAllowed.into())
	);
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(VerificationFailure::DigestNotAllowed.into())
	);
	assert_eq!(server.paths(), ["/v1/attestation", "/v1/attestation"]);
}

#[tokio::test]
async fn a_server_image_outside_the_list_fails_on_its_next_connection() {
	let approved = Attesting::default();
	let replaced = Attesting {
		digest: NEXT_DIGEST,
		..Attesting::default()
	};
	let server = MockServer::start(
		vec![Identity::official(), Identity::official()],
		Arc::new(move |seen, spki| {
			let attesting = if seen.connection == 0 {
				&approved
			} else {
				&replaced
			};
			attesting
				.answer(seen, spki)
				.unwrap_or_else(|| api(seen).with("connection", "close"))
		}),
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	client.lookup(looking_up(&record())).await.outcome.unwrap();
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(VerificationFailure::DigestNotAllowed.into())
	);
}

#[tokio::test]
async fn a_web_pki_certificate_never_reaches_the_token_checks() {
	let attesting = Attesting::default();
	let server = MockServer::start(
		vec![Identity::web_pki()],
		Arc::new(move |seen, spki| {
			attesting.answer(seen, spki).unwrap_or_else(|| api(seen))
		}),
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(client.keys().await, Err(Transient::Tls.into()));
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(Transient::Tls.into())
	);
	assert!(server.paths().is_empty());
}

#[tokio::test]
async fn an_official_certificate_for_another_host_is_transient() {
	let server = official_server(Attesting::default(), api).await;
	let client = official_client(
		&format!("https://127.0.0.1:{}", server.port),
		&[DIGEST],
	);
	assert_eq!(client.keys().await, Err(Transient::Tls.into()));
	assert!(server.paths().is_empty());
}

#[tokio::test]
async fn a_redirect_is_never_followed() {
	let elsewhere = official_server(Attesting::default(), api).await;
	let target = format!("{}/v1/attestation", elsewhere.url());
	for status in [301, 302, 303, 307, 308] {
		let target = target.clone();
		let server = MockServer::start(
			vec![Identity::official()],
			Arc::new(move |_, _| {
				Answer::new(status, "").with("location", &target)
			}),
		)
		.await;
		let client = official_client(&server.url(), &[DIGEST]);
		assert_eq!(
			client.lookup(looking_up(&record())).await.outcome,
			Err(Transient::UnexpectedStatus { status }.into())
		);
		assert_eq!(server.paths(), ["/v1/attestation"]);
	}
	assert!(elsewhere.paths().is_empty());
}

#[tokio::test]
async fn a_status_alarm_fails_verification_and_no_call_is_sent() {
	let server = official_server(
		Attesting {
			alarm: json!({"method": "SetIamPolicy", "time": "2026-11-20T10:00:00Z"}),
			..Attesting::default()
		},
		api,
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(
		client.unenroll(&record()).await,
		Err(VerificationFailure::Alarm.into())
	);
	assert_eq!(server.paths(), CHECKS);

	let quiet = official_server(
		Attesting {
			alarm: json!(false),
			..Attesting::default()
		},
		api,
	)
	.await;
	assert!(official_client(&quiet.url(), &[DIGEST])
		.keys()
		.await
		.is_ok());
}

#[tokio::test]
async fn outages_and_captive_portals_are_transient() {
	let cases: [(&str, Answer, PushError); 4] = [
		(
			"/v1/attestation",
			Answer::new(500, ""),
			Transient::ServerError { status: 500 }.into(),
		),
		(
			"/v1/attestation",
			Answer::new(200, "<html>Sign in to Wi-Fi</html>"),
			GateFailure::Malformed.into(),
		),
		(
			"/v1/keys",
			Answer::new(404, ""),
			Transient::UnexpectedStatus { status: 404 }.into(),
		),
		(
			"/v1/status",
			Answer::new(200, "maintenance"),
			Transient::MalformedResponse.into(),
		),
	];
	for (path, answer, expected) in cases {
		let server = MockServer::start(
			vec![Identity::official()],
			answering(path, answer, |_| true),
		)
		.await;
		let client = official_client(&server.url(), &[DIGEST]);
		assert_eq!(
			client.lookup(looking_up(&record())).await.outcome,
			Err(expected),
			"{path}"
		);
	}
}

const HUGE: &str = "9223372036854775";

#[tokio::test]
async fn an_unproven_server_cannot_set_a_retry_time() {
	for wait in ["1", "10", HUGE] {
		for (status, expected) in [
			(429, Transient::RateLimited { retry_after: None }),
			(503, Transient::Unavailable { retry_after: None }),
		] {
			let answer = Answer::new(status, "").with("retry-after", wait);
			let server = MockServer::start(
				vec![Identity::official()],
				answering("/v1/attestation", answer, |_| true),
			)
			.await;
			let client = official_client(&server.url(), &[DIGEST]);
			assert_eq!(
				client.lookup(looking_up(&record())).await.outcome,
				Err(expected.into())
			);
			assert_eq!(server.paths(), ["/v1/attestation"]);
		}
	}
}

#[tokio::test]
async fn an_earlier_proof_does_not_let_a_later_unproven_answer_set_a_retry_time(
) {
	let attestations = AtomicUsize::new(0);
	let answer = Answer::new(503, "").with("retry-after", "10");
	let server = MockServer::start(
		vec![Identity::official()],
		answering("/v1/attestation", answer, move |_| {
			attestations.fetch_add(1, Ordering::SeqCst) > 0
		}),
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert!(client.lookup(looking_up(&record())).await.outcome.is_ok());
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(Transient::Unavailable { retry_after: None }.into())
	);
	assert_eq!(
		trace(&server),
		[on(0, &CALL), on(0, &["/v1/attestation"])].concat()
	);
}

#[tokio::test]
async fn a_proven_server_sets_a_retry_time_of_at_most_an_hour() {
	for path in ["/v1/keys", "/v1/status", "/v1/lookup"] {
		for (wait, seconds) in
			[("10", 10), ("3600", 3600), ("3601", 3600), (HUGE, 3600)]
		{
			let answer = Answer::new(503, "").with("retry-after", wait);
			let server = MockServer::start(
				vec![Identity::official()],
				answering(path, answer, |_| true),
			)
			.await;
			let client = official_client(&server.url(), &[DIGEST]);
			assert_eq!(
				client.lookup(looking_up(&record())).await.outcome,
				Err(Transient::Unavailable {
					retry_after: Some(Duration::from_secs(seconds)),
				}
				.into()),
				"{path} {wait}"
			);
		}
	}
}

#[tokio::test]
async fn a_custom_servers_retry_time_is_at_most_an_hour() {
	for path in ["/v1/keys", "/v1/lookup"] {
		let answer = Answer::new(503, "").with("retry-after", HUGE);
		let server = MockServer::start(
			vec![Identity::web_pki()],
			answering(path, answer, |_| true),
		)
		.await;
		assert_eq!(
			custom_client(&server.url())
				.lookup(looking_up(&record()))
				.await
				.outcome,
			Err(Transient::Unavailable {
				retry_after: Some(Duration::from_secs(3600)),
			}
			.into()),
			"{path}"
		);
	}
}

async fn holds_a_connection(client: &PushClient) -> bool {
	client.connection.lock().await.is_some()
}

async fn times_out_and_drops_the_connection(at: usize) {
	let server = MockServer::start(
		vec![Identity::official()],
		answering(CALL[at], Answer::never(), |seen| seen.connection == 0),
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]).within(IMPATIENT);
	let outcome = timeout(
		WELL_UNDER_THE_DEFAULTS,
		client.lookup(looking_up(&record())),
	)
	.await
	.map(|answered| answered.outcome);
	assert_eq!(outcome, Ok(Err(Transient::Timeout.into())), "{}", CALL[at]);
	assert!(!holds_a_connection(&client).await, "{}", CALL[at]);
	assert!(
		client.lookup(looking_up(&record())).await.outcome.is_ok(),
		"{}",
		CALL[at]
	);
	assert_eq!(trace(&server), [on(0, &CALL[..=at]), on(1, &CALL)].concat());
}

#[tokio::test]
async fn a_request_that_never_answers_times_out_and_drops_the_connection() {
	tokio::join!(
		times_out_and_drops_the_connection(0),
		times_out_and_drops_the_connection(1),
		times_out_and_drops_the_connection(2),
		times_out_and_drops_the_connection(3),
	);
}

#[tokio::test]
async fn an_unreachable_server_is_transient() {
	let client = official_client("https://localhost:1", &[DIGEST]);
	assert_eq!(client.keys().await, Err(Transient::Network.into()));
}

#[tokio::test]
async fn a_reused_connection_is_attested_again_before_each_call() {
	let server = official_server(Attesting::default(), api).await;
	let client = official_client(&server.url(), &[DIGEST]);
	client.lookup(looking_up(&record())).await.outcome.unwrap();
	client.lookup(looking_up(&record())).await.outcome.unwrap();
	let expected: Vec<String> =
		[checked("/v1/lookup"), checked("/v1/lookup")].concat();
	assert_eq!(server.paths(), expected);
	assert!(server.seen().iter().all(|seen| seen.connection == 0));
}

#[tokio::test]
async fn a_restarted_server_with_a_new_tls_key_is_attested_on_the_new_connection(
) {
	let first = Identity::official();
	let second = Identity::official();
	assert_ne!(first.spki_sha256(), second.spki_sha256());
	let attesting = Attesting::default();
	let server = MockServer::start(
		vec![first, second],
		Arc::new(move |seen, spki| {
			attesting
				.answer(seen, spki)
				.unwrap_or_else(|| api(seen).with("connection", "close"))
		}),
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	client.lookup(looking_up(&record())).await.outcome.unwrap();
	client.lookup(looking_up(&record())).await.outcome.unwrap();
	let connections: Vec<usize> =
		server.seen().iter().map(|seen| seen.connection).collect();
	assert_eq!(connections, [0, 0, 0, 0, 1, 1, 1, 1]);
}

#[tokio::test]
async fn server_answers_map_to_the_error_classes() {
	let lookups = Arc::new(AtomicUsize::new(0));
	let counted = lookups.clone();
	let server = official_server(Attesting::default(), move |seen| match seen
		.path
		.as_str()
	{
		"/v1/lookup" => match counted.fetch_add(1, Ordering::Relaxed) {
			0 => json_answer(403, json!({"error": "credential"})),
			1 => json_answer(404, json!({"error": "gone"})),
			2 => json_answer(400, json!({"error": "request"})),
			3 => json_answer(200, json!({"state": "registering"})),
			_ => json_answer(200, json!({"state": "unknown"})),
		},
		"/v1/enroll" => json_answer(409, json!({"error": "exists"})),
		"/v1/update" => json_answer(413, json!({"error": "request"})),
		"/v1/confirm" => json_answer(422, json!({"error": "destination"})),
		_ => json_answer(503, json!({"error": "unavailable"}))
			.with("retry-after", "10"),
	})
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(PushError::CredentialRejected)
	);
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(PushError::Gone)
	);
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(PushError::Request(RequestFault::Malformed))
	);
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Ok(Registration::Registering)
	);
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(Transient::MalformedResponse.into())
	);
	assert_eq!(
		client.enroll(&subscription()).await,
		Err(PushError::Conflict(Conflict::Exists))
	);
	assert_eq!(
		client
			.update(Update {
				current: &subscription(),
				new: &subscription(),
			})
			.await
			.outcome,
		Err(PushError::Request(RequestFault::TooLarge))
	);
	assert_eq!(
		client
			.confirm(Confirm {
				subscription: &subscription(),
				code: CODE,
			})
			.await,
		Err(PushError::DestinationRejected)
	);
	assert_eq!(
		client.unenroll(&record()).await,
		Err(Transient::Unavailable {
			retry_after: Some(Duration::from_secs(10)),
		}
		.into())
	);
}

#[tokio::test]
async fn a_confirm_still_registering_answers_registering() {
	let server = official_server(Attesting::default(), |_| {
		json_answer(202, json!({"state": "registering"}))
	})
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(
		client
			.confirm(Confirm {
				subscription: &subscription(),
				code: CODE,
			})
			.await,
		Ok(Confirmation::Registering)
	);
}

async fn custom_server(
	keys: serde_json::Value,
	identity: Identity,
) -> MockServer {
	MockServer::start(
		vec![identity],
		Arc::new(move |seen, _| match seen.path.as_str() {
			"/v1/keys" => json_answer(200, keys.clone()),
			_ => api(seen),
		}),
	)
	.await
}

#[tokio::test]
async fn a_custom_server_is_trusted_by_its_constant_keys_alone() {
	let server = custom_server(
		json!({"relayKey": RELAY_KEY, "vapidKey": VAPID_KEY}),
		Identity::web_pki(),
	)
	.await;
	let client = custom_client(&server.url());
	client.enroll(&subscription()).await.unwrap();
	assert_eq!(client.keys().await.unwrap().relay_key.hex(), RELAY_KEY);
	assert_eq!(server.paths(), ["/v1/keys", "/v1/enroll", "/v1/keys"]);
}

#[tokio::test]
async fn a_custom_server_with_other_keys_fails_verification_before_any_call() {
	let relay = RelayKey::from_hex(RELAY_KEY).unwrap();
	let server = custom_server(
		json!({"relayKey": RELAY_KEY, "vapidKey": URL_SAFE_NO_PAD.encode(relay.bytes())}),
		Identity::web_pki(),
	)
	.await;
	let client = custom_client(&server.url());
	assert_eq!(
		client.enroll(&subscription()).await,
		Err(VerificationFailure::KeysMismatch.into())
	);
	assert_eq!(server.paths(), ["/v1/keys"]);
}

#[tokio::test]
async fn a_custom_server_without_a_trusted_certificate_is_transient() {
	let server = custom_server(
		json!({"relayKey": RELAY_KEY, "vapidKey": VAPID_KEY}),
		Identity::official(),
	)
	.await;
	let client = custom_client(&server.url());
	assert_eq!(
		client.enroll(&subscription()).await,
		Err(Transient::Tls.into())
	);
	assert!(server.paths().is_empty());
}

async fn emulator_server() -> (MockServer, String) {
	let attesting = Attesting::default();
	let server = MockServer::start(
		vec![Identity::emulator_host()],
		Arc::new(move |seen, spki| {
			attesting.answer(seen, spki).unwrap_or_else(|| api(seen))
		}),
	)
	.await;
	let url = format!("https://127.0.0.1:{}", server.port);
	(server, url)
}

fn bundled_roots_custom_client(url: &str) -> PushClient {
	PushClient::new(&ServerConfig {
		url,
		anchors: Anchors::Custom(custom_anchors(RELAY_KEY, VAPID_KEY)),
	})
	.unwrap()
}

#[cfg(not(feature = "e2e-root"))]
#[tokio::test]
async fn a_custom_server_from_a_local_ca_is_refused_without_e2e_root() {
	let (server, url) = emulator_server().await;
	assert_eq!(
		bundled_roots_custom_client(&url).keys().await,
		Err(Transient::Tls.into())
	);
	assert!(server.paths().is_empty());
}

#[cfg(feature = "e2e-root")]
fn extra_root_custom_client(url: &str, extra_root: &[u8]) -> PushClient {
	PushClient::new(&ServerConfig {
		url,
		anchors: Anchors::Custom(CustomAnchors {
			extra_root: Some(extra_root),
			..custom_anchors(RELAY_KEY, VAPID_KEY)
		}),
	})
	.unwrap()
}

#[cfg(feature = "e2e-root")]
#[tokio::test]
async fn e2e_root_lets_a_custom_client_reach_an_ip_san_server_from_a_local_ca()
{
	let (server, url) = emulator_server().await;
	let (root, _) = local_ca();
	for extra_root in [root.to_der().unwrap(), root.to_pem().unwrap()] {
		let client = extra_root_custom_client(&url, &extra_root);
		assert_eq!(client.keys().await.unwrap().relay_key.hex(), RELAY_KEY);
		client.enroll(&subscription()).await.unwrap();
	}
	assert!(bundled_roots_custom_client(&url).keys().await.is_err());
	assert_eq!(
		server.paths(),
		["/v1/keys", "/v1/keys", "/v1/enroll"].repeat(2)
	);
}

#[cfg(feature = "e2e-root")]
#[tokio::test]
async fn the_official_path_never_trusts_the_e2e_root() {
	let (server, url) = emulator_server().await;
	let (root, _) = local_ca();
	let custom = extra_root_custom_client(&url, &root.to_der().unwrap());
	assert!(custom.keys().await.is_ok());
	let official = official_client(&url, &[DIGEST]);
	assert_eq!(official.keys().await, Err(Transient::Tls.into()));
	assert_eq!(server.paths(), ["/v1/keys"]);
}

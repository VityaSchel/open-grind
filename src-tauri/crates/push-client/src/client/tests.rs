use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use relay_protocol::{Credential, RelayKey};
use serde_json::json;

use super::PushClient;
#[cfg(feature = "e2e-root")]
use crate::config::CustomAnchors;
use crate::config::{Anchors, ServerConfig};
use crate::error::{
	Conflict, PushError, RequestFault, Transient, VerificationFailure,
};
use crate::test_support::{
	allow_list, claims, custom_anchors, custom_client, header, mint,
	official_client, pki, rsa_key, signed_list, Answer, Attesting, Claims,
	Identity, MockServer, Seen, DIGEST, NEXT_DIGEST, OTHER_SEED, RELAY_KEY,
	VAPID_KEY,
};
#[cfg(feature = "e2e-root")]
use crate::test_support::{bundled_roots_official_client, local_ca};
use crate::wire::{
	Confirm, Confirmation, Destination, Record, Registration, Subscription,
	Update,
};

const ENDPOINT: &str = "https://ntfy.sh/upAbCdEf123456?up=1";
const P256DH: &str = "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
const AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";
const CODE: &str = "Zm9vYmFyYmF6cXV4cXV1dQ";
const FCM_TOKEN: &str = "fQ3x:APA91bH_token-value";
const CHECKS: [&str; 3] = ["/v1/attestation", "/v1/keys", "/v1/status"];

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
	sendable(client.lookup(&record()));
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
		vec![Identity::web_pki()],
		Arc::new(move |seen, spki| {
			attesting.answer(seen, spki).unwrap_or_else(|| posts(seen))
		}),
	)
	.await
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
		client.lookup(&record()).await.unwrap(),
		Registration::Ready(FCM_TOKEN.to_owned())
	);
	client
		.update(Update {
			current: &subscription(),
			new: &moved,
		})
		.await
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
async fn a_digest_outside_the_bootstrap_is_checked_once_against_the_signed_list(
) {
	let server = official_server(
		Attesting {
			digest: NEXT_DIGEST,
			allow_list: allow_list(2, &[DIGEST, NEXT_DIGEST]),
			..Attesting::default()
		},
		api,
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	client.keys().await.unwrap();
	client.keys().await.unwrap();
	assert_eq!(
		server.paths(),
		[
			"/v1/attestation",
			"/v1/allowlist",
			"/v1/keys",
			"/v1/status",
			"/v1/attestation",
			"/v1/keys",
			"/v1/status",
		]
	);
}

#[tokio::test]
async fn a_digest_left_out_of_a_newer_signed_list_fails_verification() {
	let server = official_server(
		Attesting {
			digest: NEXT_DIGEST,
			allow_list: allow_list(2, &[DIGEST]),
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
	assert!(!server.paths().contains(&"/v1/enroll".to_owned()));
}

#[tokio::test]
async fn a_newer_signed_list_revokes_a_bootstrap_digest() {
	let upgraded = Attesting {
		digest: NEXT_DIGEST,
		allow_list: allow_list(2, &[NEXT_DIGEST]),
		..Attesting::default()
	};
	let rolled_back = Attesting::default();
	let server = MockServer::start(
		vec![Identity::web_pki(), Identity::web_pki()],
		Arc::new(move |seen, spki| {
			let attesting = if seen.connection == 0 {
				&upgraded
			} else {
				&rolled_back
			};
			attesting
				.answer(seen, spki)
				.unwrap_or_else(|| api(seen).with("connection", "close"))
		}),
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	client.lookup(&record()).await.unwrap();
	assert_eq!(
		client.lookup(&record()).await,
		Err(VerificationFailure::DigestNotAllowed.into())
	);
}

#[tokio::test]
async fn a_replayed_list_no_newer_than_the_bootstrap_widens_nothing() {
	let server = official_server(
		Attesting {
			digest: NEXT_DIGEST,
			allow_list: allow_list(1, &[DIGEST, NEXT_DIGEST]),
			..Attesting::default()
		},
		api,
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(
		client.keys().await,
		Err(VerificationFailure::DigestNotAllowed.into())
	);
}

#[tokio::test]
async fn a_forged_allow_list_fails_verification() {
	let list = format!(r#"{{"sequence":9,"digests":["{NEXT_DIGEST}"]}}"#);
	let server = official_server(
		Attesting {
			digest: NEXT_DIGEST,
			allow_list: signed_list(&list, &OTHER_SEED),
			..Attesting::default()
		},
		api,
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(
		client.keys().await,
		Err(VerificationFailure::AllowListSignature.into())
	);
}

#[tokio::test]
async fn an_untrusted_certificate_never_reaches_the_token_checks() {
	let pki = pki();
	let forged = mint(
		&header(&[&pki.leaf, &pki.intermediate, &pki.root]),
		&claims(Claims::default()),
		&rsa_key(),
	);
	let server = MockServer::start(
		vec![Identity::self_signed()],
		Arc::new(move |seen, _| match seen.path.as_str() {
			"/v1/attestation" => Answer::new(200, forged.clone()),
			_ => api(seen),
		}),
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(client.keys().await, Err(Transient::Tls.into()));
	assert_eq!(client.lookup(&record()).await, Err(Transient::Tls.into()));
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
async fn a_trusted_certificate_whose_key_is_not_the_attested_one_fails_verification(
) {
	let server = official_server(
		Attesting {
			pinned_spki: Some([9; 32]),
			..Attesting::default()
		},
		api,
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(
		client.lookup(&record()).await,
		Err(VerificationFailure::TlsBinding.into())
	);
	assert_eq!(server.paths(), ["/v1/attestation"]);
}

#[tokio::test]
async fn keys_other_than_the_attested_set_fail_verification() {
	let relay = RelayKey::from_hex(RELAY_KEY).unwrap();
	let server = official_server(
		Attesting {
			keys: json!({
				"relayKey": RELAY_KEY,
				"vapidKey": URL_SAFE_NO_PAD.encode(relay.bytes()),
			}),
			..Attesting::default()
		},
		api,
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(
		client.enroll(&subscription()).await,
		Err(VerificationFailure::KeysBinding.into())
	);
	assert_eq!(server.paths(), ["/v1/attestation", "/v1/keys"]);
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
			Answer::new(503, "").with("retry-after", "10"),
			Transient::Unavailable {
				retry_after: Some(Duration::from_secs(10)),
			}
			.into(),
		),
		(
			"/v1/attestation",
			Answer::new(200, "<html>Sign in to Wi-Fi</html>"),
			Transient::MalformedResponse.into(),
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
		let answer = Arc::new(answer);
		let attesting = Attesting::default();
		let server = MockServer::start(
			vec![Identity::web_pki()],
			Arc::new(move |seen, spki| {
				if seen.path == path {
					Answer {
						status: answer.status,
						headers: answer.headers.clone(),
						body: answer.body.clone(),
					}
				} else {
					attesting.answer(seen, spki).unwrap_or_else(|| api(seen))
				}
			}),
		)
		.await;
		let client = official_client(&server.url(), &[DIGEST]);
		assert_eq!(client.lookup(&record()).await, Err(expected), "{path}");
	}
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
	client.lookup(&record()).await.unwrap();
	client.lookup(&record()).await.unwrap();
	let expected: Vec<String> =
		[checked("/v1/lookup"), checked("/v1/lookup")].concat();
	assert_eq!(server.paths(), expected);
	assert!(server.seen().iter().all(|seen| seen.connection == 0));
}

#[tokio::test]
async fn a_restarted_server_with_a_new_tls_key_is_attested_on_the_new_connection(
) {
	let first = Identity::web_pki();
	let second = Identity::web_pki();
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
	client.lookup(&record()).await.unwrap();
	client.lookup(&record()).await.unwrap();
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
		client.lookup(&record()).await,
		Err(PushError::CredentialRejected)
	);
	assert_eq!(client.lookup(&record()).await, Err(PushError::Gone));
	assert_eq!(
		client.lookup(&record()).await,
		Err(PushError::Request(RequestFault::Malformed))
	);
	assert_eq!(
		client.lookup(&record()).await,
		Ok(Registration::Registering)
	);
	assert_eq!(
		client.lookup(&record()).await,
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
			.await,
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
		Identity::self_signed(),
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
	let official = bundled_roots_official_client(&url, &[DIGEST]);
	assert_eq!(official.keys().await, Err(Transient::Tls.into()));
	assert_eq!(server.paths(), ["/v1/keys"]);
}

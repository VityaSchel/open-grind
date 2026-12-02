use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use relay_protocol::RelayKey;
use serde_json::{json, Value};

use super::{api, looking_up, on, record, trace, CALL};
use crate::error::{
	Claim, GateFailure, PushError, Transient, VerificationFailure,
};
use crate::test_support::{
	official_client, Answer, Attesting, Handler, Identity, MockServer, DIGEST,
	NEXT_DIGEST, RELAY_KEY,
};

fn other_keys() -> Value {
	let relay = RelayKey::from_hex(RELAY_KEY).unwrap();
	json!({
		"relayKey": RELAY_KEY,
		"vapidKey": URL_SAFE_NO_PAD.encode(relay.bytes()),
	})
}

fn mismatched() -> Attesting {
	Attesting {
		keys: other_keys(),
		..Attesting::default()
	}
}

fn by_connection(attestings: Vec<Attesting>) -> Handler {
	Arc::new(move |seen, spki| {
		let last = attestings.len() - 1;
		attestings[seen.connection.min(last)]
			.answer(seen, spki)
			.unwrap_or_else(|| api(seen))
	})
}

async fn server(
	identities: Vec<Identity>,
	attestings: Vec<Attesting>,
) -> MockServer {
	MockServer::start(identities, by_connection(attestings)).await
}

#[tokio::test]
async fn a_keys_mismatch_is_retried_once_on_a_fresh_connection_and_token() {
	let server = server(
		vec![Identity::official(), Identity::official()],
		vec![mismatched(), Attesting::default()],
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert!(client.lookup(looking_up(&record())).await.outcome.is_ok());
	assert_eq!(
		trace(&server),
		[on(0, &["/v1/attestation", "/v1/keys"]), on(1, &CALL),].concat()
	);
}

fn mismatched_from_its_second_call(mismatched_connections: usize) -> Handler {
	let keys_seen = AtomicUsize::new(0);
	Arc::new(move |seen, spki| {
		let reused = seen.path == "/v1/keys"
			&& keys_seen.fetch_add(1, Ordering::SeqCst) > 0;
		let attesting = if reused && seen.connection < mismatched_connections {
			mismatched()
		} else {
			Attesting::default()
		};
		attesting.answer(seen, spki).unwrap_or_else(|| api(seen))
	})
}

#[tokio::test]
async fn a_keys_mismatch_on_a_reused_connection_is_retried_once_on_a_fresh_one()
{
	let server = MockServer::start(
		vec![Identity::official(), Identity::official()],
		mismatched_from_its_second_call(1),
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert!(client.lookup(looking_up(&record())).await.outcome.is_ok());
	assert!(client.lookup(looking_up(&record())).await.outcome.is_ok());
	assert_eq!(
		trace(&server),
		[
			on(0, &CALL),
			on(0, &["/v1/attestation", "/v1/keys"]),
			on(1, &CALL),
		]
		.concat()
	);
}

#[tokio::test]
async fn a_keys_mismatch_on_a_reused_connection_and_the_fresh_one_fails() {
	let server = MockServer::start(
		vec![Identity::official()],
		mismatched_from_its_second_call(2),
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert!(client.lookup(looking_up(&record())).await.outcome.is_ok());
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(VerificationFailure::KeysBinding.into())
	);
	assert_eq!(
		trace(&server),
		[
			on(0, &CALL),
			on(0, &["/v1/attestation", "/v1/keys"]),
			on(1, &["/v1/attestation", "/v1/keys"]),
		]
		.concat()
	);
	assert!(client.lookup(looking_up(&record())).await.outcome.is_ok());
	assert_eq!(trace(&server)[7..], on(2, &CALL));
}

#[tokio::test]
async fn a_second_keys_mismatch_fails_verification_without_a_third_attempt() {
	let server = server(
		vec![Identity::official()],
		vec![mismatched(), mismatched(), Attesting::default()],
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(VerificationFailure::KeysBinding.into())
	);
	assert_eq!(
		trace(&server),
		[
			on(0, &["/v1/attestation", "/v1/keys"]),
			on(1, &["/v1/attestation", "/v1/keys"]),
		]
		.concat()
	);
}

#[tokio::test]
async fn a_keys_mismatch_then_a_network_failure_is_transient() {
	let server = MockServer::accepting(
		1,
		vec![Identity::official()],
		by_connection(vec![mismatched()]),
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(Transient::Network.into())
	);
	assert_eq!(trace(&server), on(0, &["/v1/attestation", "/v1/keys"]));
}

#[tokio::test]
async fn a_keys_mismatch_then_a_tls_failure_is_transient() {
	let server = server(
		vec![Identity::official(), Identity::web_pki()],
		vec![mismatched()],
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(Transient::Tls.into())
	);
	assert_eq!(trace(&server), on(0, &["/v1/attestation", "/v1/keys"]));
}

#[tokio::test]
async fn a_keys_mismatch_then_a_gate_failure_is_transient() {
	let relayed = Attesting {
		pinned_spki: Some([9; 32]),
		..mismatched()
	};
	let server =
		server(vec![Identity::official()], vec![mismatched(), relayed]).await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(GateFailure::TlsBinding.into())
	);
	assert_eq!(
		trace(&server),
		[
			on(0, &["/v1/attestation", "/v1/keys"]),
			on(1, &["/v1/attestation"]),
		]
		.concat()
	);
}

#[tokio::test]
async fn a_keys_mismatch_then_an_outage_is_transient() {
	let attestings = [mismatched(), Attesting::default()];
	let server = MockServer::start(
		vec![Identity::official()],
		Arc::new(move |seen, spki| {
			if seen.connection == 1 && seen.path == "/v1/keys" {
				return Answer::new(503, "");
			}
			attestings[seen.connection.min(1)]
				.answer(seen, spki)
				.unwrap_or_else(|| api(seen))
		}),
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(Transient::Unavailable { retry_after: None }.into())
	);
}

#[tokio::test]
async fn a_keys_mismatch_then_a_failing_claim_fails_verification() {
	let replaced = Attesting {
		digest: NEXT_DIGEST,
		..Attesting::default()
	};
	let server =
		server(vec![Identity::official()], vec![mismatched(), replaced]).await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(VerificationFailure::DigestNotAllowed.into())
	);
}

#[tokio::test]
async fn other_verification_failures_are_not_retried() {
	let replaced = Attesting {
		digest: NEXT_DIGEST,
		..Attesting::default()
	};
	let debugged = Attesting {
		edit: |claims| claims["dbgstat"] = json!("enabled"),
		..Attesting::default()
	};
	for (failing, failure) in [
		(replaced, VerificationFailure::DigestNotAllowed),
		(debugged, VerificationFailure::Claim(Claim::DebugStatus)),
	] {
		let server = server(
			vec![Identity::official()],
			vec![failing, Attesting::default()],
		)
		.await;
		let client = official_client(&server.url(), &[DIGEST]);
		assert_eq!(
			client.lookup(looking_up(&record())).await.outcome,
			Err(failure.into())
		);
		assert!(server.seen().iter().all(|seen| seen.connection == 0));
	}
}

#[tokio::test]
async fn a_rotation_on_an_open_connection_is_transient_and_the_next_one_works()
{
	let before = Identity::official();
	let after = Identity::official();
	let after_spki = after.spki_sha256();
	assert_ne!(before.spki_sha256(), after_spki);
	let rotated = Arc::new(AtomicBool::new(false));
	let swap = rotated.clone();
	let server = MockServer::start(
		vec![before, after],
		Arc::new(move |seen, spki| {
			let current = Attesting {
				pinned_spki: rotated
					.load(Ordering::SeqCst)
					.then_some(after_spki),
				..Attesting::default()
			};
			current.answer(seen, spki).unwrap_or_else(|| api(seen))
		}),
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert!(client.lookup(looking_up(&record())).await.outcome.is_ok());

	swap.store(true, Ordering::SeqCst);
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(GateFailure::TlsBinding.into())
	);
	assert!(client.lookup(looking_up(&record())).await.outcome.is_ok());

	assert_eq!(
		trace(&server),
		[on(0, &CALL), on(0, &["/v1/attestation"]), on(1, &CALL)].concat()
	);
}

#[tokio::test]
async fn every_connection_stands_on_its_own_key_and_token() {
	let calls = Arc::new(AtomicUsize::new(0));
	let counted = calls.clone();
	let server = MockServer::start(
		(0..4).map(|_| Identity::official()).collect(),
		Arc::new(move |seen, spki| {
			counted.fetch_add(1, Ordering::SeqCst);
			Attesting::default()
				.answer(seen, spki)
				.unwrap_or_else(|| api(seen).with("connection", "close"))
		}),
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	for _ in 0..4 {
		assert!(client.lookup(looking_up(&record())).await.outcome.is_ok());
	}
	let connections: Vec<usize> =
		server.seen().iter().map(|seen| seen.connection).collect();
	assert_eq!(connections, [[0; 3], [1; 3], [2; 3], [3; 3]].concat());
	assert_eq!(calls.load(Ordering::SeqCst), 12);
}

#[tokio::test]
async fn a_gate_failure_is_never_remembered_as_a_verification_failure() {
	let relayed = Attesting {
		pinned_spki: Some([9; 32]),
		..Attesting::default()
	};
	let server = server(
		vec![Identity::official()],
		vec![relayed, Attesting::default()],
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert!(matches!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(PushError::Transient(Transient::Gate(
			GateFailure::TlsBinding
		)))
	));
	assert!(client.lookup(looking_up(&record())).await.outcome.is_ok());
}

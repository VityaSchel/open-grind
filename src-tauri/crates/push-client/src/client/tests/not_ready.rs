use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::{
	answering, api, json_answer, looking_up, official_server, record,
	subscription, CHECKS, CODE,
};
use crate::client::PushClient;
use crate::error::{GateFailure, PushError, Transient};
use crate::test_support::{
	official_client, Answer, Attesting, Identity, MockServer, DIGEST,
	NEXT_DIGEST,
};
use crate::wire::{Confirm, Update};

const CALLS: [&str; 6] = [
	"/v1/keys",
	"/v1/enroll",
	"/v1/confirm",
	"/v1/lookup",
	"/v1/update",
	"/v1/unenroll",
];
const PROVISIONING_NONCE: &str =
	"push-provision-v1:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

async fn failure(client: &PushClient, call: &str) -> Option<PushError> {
	let subscription = subscription();
	let record = record();
	match call {
		"/v1/keys" => client.keys().await.err(),
		"/v1/enroll" => client.enroll(&subscription).await.err(),
		"/v1/confirm" => client
			.confirm(Confirm {
				subscription: &subscription,
				code: CODE,
			})
			.await
			.err(),
		"/v1/lookup" => client.lookup(looking_up(&record)).await.outcome.err(),
		"/v1/update" => client
			.update(Update {
				current: &subscription,
				new: &subscription,
			})
			.await
			.outcome
			.err(),
		"/v1/unenroll" => client.unenroll(&record).await.err(),
		other => panic!("{other}"),
	}
}

fn unavailable() -> Answer {
	json_answer(503, json!({"error": "unavailable"})).with("retry-after", "30")
}

fn later(retry_after: Option<u64>) -> Option<PushError> {
	let retry_after = retry_after.map(Duration::from_secs);
	Some(Transient::Unavailable { retry_after }.into())
}

#[tokio::test]
async fn a_server_that_answers_503_everywhere_is_later_for_every_call() {
	for call in CALLS {
		let server = MockServer::start(
			vec![Identity::official()],
			Arc::new(|_, _| unavailable()),
		)
		.await;
		let client = official_client(&server.url(), &[DIGEST]);
		for _ in 0..3 {
			assert_eq!(failure(&client, call).await, later(None), "{call}");
		}
		assert_eq!(server.paths(), ["/v1/attestation"; 3], "{call}");
	}
}

#[tokio::test]
async fn a_503_on_any_one_path_is_later_for_every_call_that_reaches_it() {
	for call in CALLS {
		for path in CHECKS.into_iter().chain([call]) {
			let server = MockServer::start(
				vec![Identity::official()],
				answering(path, unavailable(), |_| true),
			)
			.await;
			let client = official_client(&server.url(), &[DIGEST]);
			let told = (path != "/v1/attestation").then_some(30);
			assert_eq!(
				failure(&client, call).await,
				later(told),
				"{call} with 503 on {path}"
			);
		}
	}
}

#[tokio::test]
async fn a_server_that_becomes_ready_is_used_without_anything_being_reset() {
	let asked = AtomicUsize::new(0);
	let server = MockServer::start(
		vec![Identity::official()],
		answering("/v1/attestation", unavailable(), move |_| {
			asked.fetch_add(1, Ordering::SeqCst) < 20
		}),
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	for _ in 0..20 {
		assert_eq!(failure(&client, "/v1/lookup").await, later(None));
	}
	assert_eq!(failure(&client, "/v1/lookup").await, None);
}

fn spoiled(claims: &mut Value) {
	claims["iss"] = json!("https://issuer.example");
	claims["dbgstat"] = json!("enabled");
	claims["secboot"] = json!(false);
	claims["submods"]["container"]["image_digest"] = json!("latest");
}

fn for_provisioning(claims: &mut Value) {
	let origin = claims["aud"].as_str().unwrap().to_owned();
	claims["aud"] = json!(format!("{origin}/provision"));
}

async fn is_refused_at_the_gate(edit: fn(&mut Value), expected: GateFailure) {
	for call in CALLS {
		let server = official_server(
			Attesting {
				digest: NEXT_DIGEST,
				alarm: json!({"method": "SetIamPolicy"}),
				edit,
				..Attesting::default()
			},
			api,
		)
		.await;
		let client = official_client(&server.url(), &[DIGEST]);
		assert_eq!(
			failure(&client, call).await,
			Some(PushError::Transient(Transient::Gate(expected))),
			"{call}"
		);
		assert_eq!(server.paths(), ["/v1/attestation"], "{call}");
	}
}

#[tokio::test]
async fn a_provisioning_token_on_a_client_path_is_later_and_fires_nothing() {
	is_refused_at_the_gate(
		|claims| {
			for_provisioning(claims);
			claims["eat_nonce"] = json!(PROVISIONING_NONCE);
		},
		GateFailure::Audience,
	)
	.await;
	is_refused_at_the_gate(
		|claims| {
			for_provisioning(claims);
			claims["eat_nonce"] = json!([PROVISIONING_NONCE]);
			spoiled(claims);
		},
		GateFailure::Audience,
	)
	.await;
}

#[tokio::test]
async fn the_provisioning_audience_alone_is_later_whatever_else_the_token_says()
{
	is_refused_at_the_gate(for_provisioning, GateFailure::Audience).await;
	is_refused_at_the_gate(
		|claims| {
			let audience = claims["aud"].as_str().unwrap().to_owned();
			claims["aud"] = json!([format!("{audience}/provision")]);
		},
		GateFailure::Audience,
	)
	.await;
	is_refused_at_the_gate(
		|claims| {
			let audience = claims["aud"].as_str().unwrap().to_owned();
			claims["aud"] = json!(format!("{audience}/dev/project/provision"));
		},
		GateFailure::Audience,
	)
	.await;
}

#[tokio::test]
async fn a_token_without_a_tls_nonce_is_later_whatever_else_the_token_says() {
	let without_a_tls_nonce: [fn(&mut Value); 6] = [
		|claims| claims["eat_nonce"] = json!([]),
		|claims| claims["eat_nonce"] = json!(PROVISIONING_NONCE),
		|claims| claims["eat_nonce"] = json!([PROVISIONING_NONCE]),
		|claims| claims["eat_nonce"] = claims["eat_nonce"][1].clone(),
		|claims| claims["eat_nonce"] = Value::Null,
		|claims| {
			claims["eat_nonce"] = json!([PROVISIONING_NONCE]);
			spoiled(claims);
		},
	];
	for edit in without_a_tls_nonce {
		is_refused_at_the_gate(edit, GateFailure::TlsBinding).await;
	}
}

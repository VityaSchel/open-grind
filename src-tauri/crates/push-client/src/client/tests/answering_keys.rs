use std::sync::Arc;

use serde_json::json;

use super::{
	api, custom_server, json_answer, looking_up, official_server, record,
	subscription, IMPATIENT,
};
use crate::client::{Answered, PushClient};
use crate::error::{PushError, Transient, VerificationFailure};
use crate::keys::ServerKeys;
use crate::test_support::{
	custom_client, fresh_keys, official_client, Answer, Attesting, Identity,
	MockServer, DIGEST, NEXT_DIGEST, RELAY_KEY, VAPID_KEY,
};
use crate::wire::Update;

const CALLS: [&str; 2] = ["/v1/lookup", "/v1/update"];

async fn ask(client: &PushClient, path: &str) -> Answered<()> {
	match path {
		"/v1/lookup" => {
			let record = record();
			let Answered { outcome, keys } =
				client.lookup(looking_up(&record)).await;
			Answered {
				outcome: outcome.map(|_| ()),
				keys,
			}
		}
		"/v1/update" => {
			let subscription = subscription();
			client
				.update(Update {
					current: &subscription,
					new: &subscription,
				})
				.await
		}
		other => panic!("{other}"),
	}
}

async fn restarting(boots: &[ServerKeys]) -> MockServer {
	let attesting: Vec<Attesting> =
		boots.iter().map(Attesting::with_keys).collect();
	MockServer::start(
		boots.iter().map(|_| Identity::official()).collect(),
		Arc::new(move |seen, spki| {
			attesting[seen.connection]
				.answer(seen, spki)
				.unwrap_or_else(|| api(seen).with("connection", "close"))
		}),
	)
	.await
}

#[tokio::test]
async fn every_answer_names_the_keys_of_the_connection_it_came_over() {
	for path in CALLS {
		let boots = [fresh_keys(), fresh_keys(), fresh_keys()];
		let server = restarting(&boots).await;
		let client = official_client(&server.url(), &[DIGEST]);
		for keys in boots {
			assert_eq!(
				ask(&client, path).await,
				Answered {
					outcome: Ok(()),
					keys: Some(keys),
				},
				"{path}"
			);
		}
	}
}

#[tokio::test]
async fn a_refusal_names_the_keys_of_the_server_that_refused() {
	for (status, error, expected) in [
		(404, "gone", PushError::Gone),
		(403, "credential", PushError::CredentialRejected),
		(422, "destination", PushError::DestinationRejected),
	] {
		for path in CALLS {
			let keys = fresh_keys();
			let server =
				official_server(Attesting::with_keys(&keys), move |_| {
					json_answer(status, json!({"error": error}))
				})
				.await;
			assert_eq!(
				ask(&official_client(&server.url(), &[DIGEST]), path).await,
				Answered {
					outcome: Err(expected),
					keys: Some(keys),
				},
				"{path}"
			);
		}
	}
}

#[tokio::test]
async fn an_answer_that_never_arrives_still_names_the_keys_it_was_asked_under()
{
	let keys = fresh_keys();
	let server =
		official_server(Attesting::with_keys(&keys), |_| Answer::never()).await;
	let client = official_client(&server.url(), &[DIGEST]).within(IMPATIENT);
	assert_eq!(
		ask(&client, "/v1/lookup").await,
		Answered {
			outcome: Err(Transient::Timeout.into()),
			keys: Some(keys),
		}
	);
}

#[tokio::test]
async fn a_connection_that_fails_verification_names_no_keys() {
	let server = official_server(
		Attesting {
			digest: NEXT_DIGEST,
			..Attesting::with_keys(&fresh_keys())
		},
		api,
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	for path in CALLS {
		assert_eq!(
			ask(&client, path).await,
			Answered {
				outcome: Err(VerificationFailure::DigestNotAllowed.into()),
				keys: None,
			},
			"{path}"
		);
	}
}

#[tokio::test]
async fn a_custom_server_names_no_keys() {
	let changed = fresh_keys();
	for (relay_key, vapid_key, outcome) in [
		(RELAY_KEY.to_owned(), VAPID_KEY.to_owned(), Ok(())),
		(
			changed.relay_key.hex(),
			changed.vapid_key.base64url(),
			Err(VerificationFailure::KeysMismatch.into()),
		),
	] {
		let server = custom_server(
			json!({"relayKey": relay_key, "vapidKey": vapid_key}),
			Identity::web_pki(),
		)
		.await;
		let client = custom_client(&server.url());
		for path in CALLS {
			assert_eq!(
				ask(&client, path).await,
				Answered {
					outcome,
					keys: None,
				},
				"{path}"
			);
		}
	}
}

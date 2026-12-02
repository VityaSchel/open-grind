use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::{json, Value};

use super::{DevTarget, BUILT_TARGET, DEV_PROJECT};
use crate::client::PushClient;
use crate::config::{
	Anchors, Endpoint, Official, OfficialAnchors, ServerConfig, Trust,
};
use crate::error::{GateFailure, PushError, Transient, VerificationFailure};
use crate::keys::ServerKeys;
use crate::test_support::{
	custom_client, hex, names, official_client, root_sha256, Answer, Attesting,
	Identity, MockServer, ProfileExtension, ServerLeaf, DIGEST, NEXT_DIGEST,
	PROJECT,
};

const OFFICIAL_URL: &str = "https://push.opengrind.org";
const OFFICIAL_PROJECT: &str = "opengrind-push";
const DEV_AUDIENCE: &str = "https://push.opengrind.org/dev/opengrind-push-dev";
const LOOPBACK: &str = "127.0.0.1";
const UNRESOLVABLE_HOST: &str = "push.opengrind.invalid";
const TARGET: DevTarget<'static> = DevTarget {
	connect: LOOPBACK,
	digest: DIGEST,
};

fn official_config<'a>(
	root: &'a str,
	approved_digests: &'a [&'a str],
) -> ServerConfig<'a> {
	ServerConfig {
		url: OFFICIAL_URL,
		anchors: Anchors::Official(OfficialAnchors {
			attestation_root_sha256: root,
			approved_digests,
			tokens_from: 7,
			project_id: OFFICIAL_PROJECT,
		}),
	}
}

fn official(client: &PushClient) -> &Official {
	match &client.trust {
		Trust::Official(official) => official,
		Trust::Custom(_) => panic!("the client trusts custom keys"),
	}
}

fn digests(digests: &[&str]) -> BTreeSet<String> {
	digests.iter().map(|&digest| digest.to_owned()).collect()
}

fn dev_client(url: &str) -> PushClient {
	official_client(url, &[NEXT_DIGEST]).toward(Some(TARGET))
}

fn aud_suffix(claims: &mut Value, suffix: &str) {
	let audience = claims["aud"].as_str().unwrap().to_owned();
	claims["aud"] = json!(format!("{audience}{suffix}"));
}

fn project(claims: &mut Value, project_id: &str) {
	claims["submods"]["gce"]["project_id"] = json!(project_id);
}

fn dev_token(claims: &mut Value) {
	aud_suffix(claims, "/dev/opengrind-push-dev");
	project(claims, DEV_PROJECT);
}

async fn keys_from(
	identity: Identity,
	attesting: Attesting,
	client: impl FnOnce(u16) -> PushClient,
) -> (Result<ServerKeys, PushError>, MockServer) {
	let server = MockServer::start(
		vec![identity],
		Arc::new(move |seen, spki| {
			attesting
				.answer(seen, spki)
				.unwrap_or_else(|| Answer::new(404, ""))
		}),
	)
	.await;
	let port = server.url().rsplit(':').next().unwrap().parse().unwrap();
	(client(port).keys().await, server)
}

async fn dev_verdict(
	edit: fn(&mut Value),
	digest: &'static str,
) -> Result<ServerKeys, PushError> {
	let attesting = Attesting {
		digest,
		edit,
		..Attesting::default()
	};
	keys_from(Identity::official(), attesting, |port| {
		dev_client(&format!("https://localhost:{port}"))
	})
	.await
	.0
}

async fn official_verdict(
	edit: fn(&mut Value),
) -> Result<ServerKeys, PushError> {
	let attesting = Attesting {
		edit,
		..Attesting::default()
	};
	keys_from(Identity::official(), attesting, |port| {
		official_client(&format!("https://localhost:{port}"), &[DIGEST])
	})
	.await
	.0
}

#[test]
fn without_a_dev_target_an_official_client_keeps_its_compiled_anchors() {
	let root = hex(&root_sha256());
	let client =
		PushClient::unbound(&official_config(&root, &[DIGEST])).unwrap();
	let client = client.toward(None);
	assert_eq!(client.endpoint, Endpoint::parse(OFFICIAL_URL).unwrap());
	assert_eq!(client.endpoint.connect, None);
	let official = official(&client);
	assert_eq!(official.project_id, OFFICIAL_PROJECT);
	assert_eq!(official.approved_digests, digests(&[DIGEST]));
	assert_eq!(official.audience(OFFICIAL_URL), OFFICIAL_URL);
}

#[test]
fn a_dev_target_swaps_only_the_project_audience_digest_and_dialed_address() {
	let root = hex(&root_sha256());
	let client = PushClient::unbound(&official_config(&root, &[NEXT_DIGEST]))
		.unwrap()
		.toward(Some(TARGET));
	assert_eq!(client.endpoint.connect.as_deref(), Some(LOOPBACK));
	assert_eq!(
		Endpoint {
			connect: None,
			..client.endpoint.clone()
		},
		Endpoint::parse(OFFICIAL_URL).unwrap()
	);
	let official = official(&client);
	assert_eq!(official.project_id, DEV_PROJECT);
	assert_eq!(official.approved_digests, digests(&[DIGEST]));
	assert_eq!(official.audience(OFFICIAL_URL), DEV_AUDIENCE);
	assert_eq!(official.root_sha256, root_sha256());
	assert_eq!(official.tokens_from, 7);
}

#[test]
fn a_dev_target_leaves_a_custom_server_alone() {
	let client = custom_client("https://localhost:1").toward(Some(TARGET));
	assert!(matches!(client.trust, Trust::Custom(_)));
	assert_eq!(
		client.endpoint,
		Endpoint::parse("https://localhost:1").unwrap()
	);
}

#[test]
fn a_debug_build_takes_its_dev_target_from_the_build_environment() {
	let connect = std::env::var("OG_PUSH_DEV_CONNECT").ok();
	let digest = std::env::var("OG_PUSH_DEV_DIGEST").ok();
	assert_eq!(
		BUILT_TARGET.map(|target| target.connect),
		connect.as_deref()
	);
	assert_eq!(BUILT_TARGET.map(|target| target.digest), digest.as_deref());
	let root = hex(&root_sha256());
	let client = PushClient::new(&official_config(&root, &[DIGEST])).unwrap();
	let official = official(&client);
	match BUILT_TARGET {
		Some(target) => {
			assert_eq!(
				client.endpoint.connect.as_deref(),
				Some(target.connect)
			);
			assert_eq!(official.project_id, DEV_PROJECT);
			assert_eq!(official.approved_digests, digests(&[target.digest]));
			assert_eq!(official.audience(OFFICIAL_URL), DEV_AUDIENCE);
		}
		None => {
			assert_eq!(client.endpoint.connect, None);
			assert_eq!(official.project_id, OFFICIAL_PROJECT);
			assert_eq!(official.approved_digests, digests(&[DIGEST]));
			assert_eq!(official.audience(OFFICIAL_URL), OFFICIAL_URL);
		}
	}
}

#[tokio::test]
async fn a_dev_target_dials_its_address_and_still_expects_the_url_host_in_tls()
{
	let only_the_url_host = names(|names| {
		names.dns(UNRESOLVABLE_HOST);
	});
	let identity = Identity::leaf(ServerLeaf::replacing(
		only_the_url_host,
		ProfileExtension::SubjectAltName,
	));
	let attesting = Attesting {
		edit: dev_token,
		..Attesting::default()
	};
	let (keys, server) = keys_from(identity, attesting, |port| {
		official_client(&format!("https://{UNRESOLVABLE_HOST}:{port}"), &[])
			.toward(Some(TARGET))
	})
	.await;
	keys.unwrap();
	let host = server.seen()[0].header("host").unwrap().to_owned();
	assert_eq!(
		host,
		format!(
			"{UNRESOLVABLE_HOST}:{}",
			server.url().rsplit(':').next().unwrap()
		)
	);

	let (keys, server) =
		keys_from(Identity::official(), Attesting::default(), |port| {
			official_client(&format!("https://{UNRESOLVABLE_HOST}:{port}"), &[])
				.toward(Some(TARGET))
		})
		.await;
	assert_eq!(keys, Err(Transient::Tls.into()));
	assert!(server.paths().is_empty());
}

#[tokio::test]
async fn a_dev_target_admits_a_token_of_its_project_audience_and_digest() {
	dev_verdict(dev_token, DIGEST).await.unwrap();
}

#[tokio::test]
async fn a_dev_target_refuses_every_other_audience() {
	let others: [fn(&mut Value); 4] = [
		|claims| project(claims, DEV_PROJECT),
		|claims| {
			aud_suffix(claims, "/dev/opengrind-push");
			project(claims, DEV_PROJECT);
		},
		|claims| {
			aud_suffix(claims, "/dev/opengrind-push-dev2");
			project(claims, DEV_PROJECT);
		},
		|claims| {
			aud_suffix(claims, "/dev/opengrind-push-dev/");
			project(claims, DEV_PROJECT);
		},
	];
	for edit in others {
		assert_eq!(
			dev_verdict(edit, DIGEST).await,
			Err(GateFailure::Audience.into())
		);
	}
}

#[tokio::test]
async fn a_dev_target_refuses_the_dev_audience_from_any_other_project() {
	let others: [fn(&mut Value); 3] = [
		|claims| aud_suffix(claims, "/dev/opengrind-push-dev"),
		|claims| {
			aud_suffix(claims, "/dev/opengrind-push-dev");
			project(claims, OFFICIAL_PROJECT);
		},
		|claims| {
			aud_suffix(claims, "/dev/opengrind-push-dev");
			project(claims, "opengrind-push-dev2");
		},
	];
	for edit in others {
		assert_eq!(
			dev_verdict(edit, DIGEST).await,
			Err(GateFailure::ProjectId.into())
		);
	}
}

#[tokio::test]
async fn a_dev_target_approves_its_one_digest_instead_of_the_compiled_list() {
	assert_eq!(
		dev_verdict(dev_token, NEXT_DIGEST).await,
		Err(VerificationFailure::DigestNotAllowed.into())
	);
}

#[tokio::test]
async fn an_official_client_refuses_a_dev_audience_even_for_its_own_project() {
	official_verdict(|_| {}).await.unwrap();
	let dev_audiences: [fn(&mut Value); 3] = [
		|claims| aud_suffix(claims, &format!("/dev/{PROJECT}")),
		|claims| aud_suffix(claims, "/dev/opengrind-push-dev"),
		dev_token,
	];
	for edit in dev_audiences {
		assert_eq!(
			official_verdict(edit).await,
			Err(GateFailure::Audience.into())
		);
	}
}

use std::sync::Arc;

use serde_json::{json, Value};

use super::{api, looking_up, official_server, record};
use crate::attestation::tls_nonce;
use crate::error::{
	Claim, GateFailure, PushError, Transient, VerificationFailure,
};
use crate::test_support::{
	debug_image_claims, ec_key, header, issue, mint, now, official_client,
	official_client_from, pki, production_claims, rsa_key, token, Attesting,
	Identity, Issue, MockServer, ServerLeaf, DAY, DIGEST, NEXT_DIGEST,
	UNLISTED_DIGEST,
};

const HOUR: i64 = 3600;

type Edit = fn(&mut Value);

fn set(claims: &mut Value, pointer: &str, value: Value) {
	*claims.pointer_mut(pointer).unwrap() = value;
}

fn spoil_claims(claims: &mut Value) {
	claims["iss"] = json!("https://issuer.example");
	claims["dbgstat"] = json!("enabled");
	claims["hwmodel"] = json!("GCP_SHIELDED_VM");
	claims["secboot"] = json!(false);
	set(claims, "/submods/container/image_digest", json!("latest"));
}

fn from_another_project(claims: &mut Value) {
	spoil_claims(claims);
	set(claims, "/submods/gce/project_id", json!("someone-else"));
}

fn with_another_algorithm(claims: &Value) -> String {
	let pki = pki();
	let mut header = header(&[&pki.leaf, &pki.intermediate, &pki.root]);
	header["alg"] = json!("none");
	mint(&header, claims, &pki.leaf_key)
}

fn signed_by_another_key(claims: &Value) -> String {
	let pki = pki();
	let header = header(&[&pki.leaf, &pki.intermediate, &pki.root]);
	mint(&header, claims, &rsa_key())
}

fn chained_to_another_root(claims: &Value) -> String {
	let pki = pki();
	let root = issue(Issue {
		authority: true,
		..Issue::new("Test Attestation Root", &pki.root_key)
	});
	let header = header(&[&pki.leaf, &pki.intermediate, &root]);
	mint(&header, claims, &pki.leaf_key)
}

fn with_a_broken_chain(claims: &Value) -> String {
	let pki = pki();
	let plain_key = ec_key();
	let plain = issue(Issue {
		authority: true,
		..Issue::new("Test Attestation Intermediate", &plain_key)
	});
	let header = header(&[&pki.leaf, &plain, &pki.root]);
	mint(&header, claims, &pki.leaf_key)
}

fn not_a_token(_: &Value) -> String {
	"<html>Sign in to Wi-Fi</html>".to_owned()
}

fn failing_gates() -> Vec<(GateFailure, Attesting)> {
	let spoiled = || Attesting {
		digest: NEXT_DIGEST,
		edit: spoil_claims,
		..Attesting::default()
	};
	let minted = |mint: fn(&Value) -> String| Attesting { mint, ..spoiled() };
	let edited = |edit: fn(&mut Value)| Attesting { edit, ..spoiled() };
	vec![
		(GateFailure::Malformed, minted(not_a_token)),
		(GateFailure::Algorithm, minted(with_another_algorithm)),
		(
			GateFailure::AttestationRoot,
			minted(chained_to_another_root),
		),
		(GateFailure::CertificateChain, minted(with_a_broken_chain)),
		(GateFailure::Signature, minted(signed_by_another_key)),
		(
			GateFailure::Expired,
			edited(|claims| {
				spoil_claims(claims);
				claims["exp"] = json!(now() - HOUR);
			}),
		),
		(
			GateFailure::NotYetValid,
			edited(|claims| {
				spoil_claims(claims);
				claims["nbf"] = json!(now() + HOUR);
			}),
		),
		(
			GateFailure::IssuedAt,
			edited(|claims| {
				spoil_claims(claims);
				claims["iat"] = json!(now() - 3 * HOUR);
			}),
		),
		(
			GateFailure::IssuedAt,
			edited(|claims| {
				spoil_claims(claims);
				claims["iat"] = json!(now() + HOUR);
			}),
		),
		(
			GateFailure::Audience,
			edited(|claims| {
				spoil_claims(claims);
				claims["aud"] = json!("https://sts.googleapis.com");
			}),
		),
		(GateFailure::ProjectId, edited(from_another_project)),
		(
			GateFailure::TlsBinding,
			edited(|claims| {
				spoil_claims(claims);
				claims["eat_nonce"] = json!([]);
			}),
		),
		(
			GateFailure::TlsBinding,
			Attesting {
				pinned_spki: Some([9; 32]),
				..spoiled()
			},
		),
	]
}

#[tokio::test]
async fn every_gate_failure_is_transient_and_nothing_more_is_sent() {
	for (failure, attesting) in failing_gates() {
		let server = official_server(attesting, api).await;
		let client = official_client(&server.url(), &[DIGEST]);
		assert_eq!(
			client.lookup(looking_up(&record())).await.outcome,
			Err(failure.into())
		);
		assert_eq!(server.paths(), ["/v1/attestation"], "{failure:?}");
	}
}

#[tokio::test]
async fn a_token_floor_in_the_future_is_transient_and_nothing_more_is_sent() {
	let spoiled = Attesting {
		digest: NEXT_DIGEST,
		edit: spoil_claims,
		..Attesting::default()
	};
	let server = official_server(spoiled, api).await;
	for floor in [now() + HOUR, i64::MAX] {
		let client = official_client_from(&server.url(), &[DIGEST], floor);
		assert_eq!(
			client.lookup(looking_up(&record())).await.outcome,
			Err(GateFailure::BeforeFloor.into())
		);
	}
	assert_eq!(server.paths(), ["/v1/attestation", "/v1/attestation"]);
}

#[tokio::test]
async fn a_token_older_than_the_floor_is_transient() {
	let server = official_server(
		Attesting {
			edit: |claims| claims["iat"] = json!(now() - 60),
			..Attesting::default()
		},
		api,
	)
	.await;
	let floored =
		|floor: i64| official_client_from(&server.url(), &[DIGEST], floor);
	assert_eq!(
		floored(now() - 30)
			.lookup(looking_up(&record()))
			.await
			.outcome,
		Err(GateFailure::BeforeFloor.into())
	);
	assert!(floored(now() - 120)
		.lookup(looking_up(&record()))
		.await
		.outcome
		.is_ok());
}

#[tokio::test]
async fn a_token_relayed_over_another_tls_key_is_transient() {
	let genuine = Identity::official();
	let genuine_spki = genuine.spki_sha256();
	let attacker = Identity::official();
	assert_ne!(genuine_spki, attacker.spki_sha256());
	let relayed = Attesting {
		pinned_spki: Some(genuine_spki),
		..Attesting::default()
	};
	let server = MockServer::start(
		vec![attacker],
		Arc::new(move |seen, spki| {
			relayed.answer(seen, spki).unwrap_or_else(|| api(seen))
		}),
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(GateFailure::TlsBinding.into())
	);
	assert_eq!(server.paths(), ["/v1/attestation"]);
}

#[tokio::test]
async fn a_wrong_clock_in_either_direction_is_transient() {
	let clocks: [fn() -> i64; 8] = [
		|| now() - 3 * HOUR,
		|| now() + 3 * HOUR,
		|| now() - 30 * DAY,
		|| now() + 30 * DAY,
		|| now() - 3650 * DAY,
		|| now() + 3650 * DAY,
		|| 0,
		|| i64::from(i32::MAX),
	];
	for lasting in [false, true] {
		for clock in clocks {
			let leaf = if lasting {
				ServerLeaf {
					valid: (0, now() + 7300 * DAY),
					..ServerLeaf::default()
				}
			} else {
				ServerLeaf::default()
			};
			let spoiled = Attesting {
				digest: NEXT_DIGEST,
				edit: spoil_claims,
				..Attesting::default()
			};
			let server = MockServer::start(
				vec![Identity::leaf(leaf)],
				Arc::new(move |seen, spki| {
					spoiled.answer(seen, spki).unwrap_or_else(|| api(seen))
				}),
			)
			.await;
			let client = official_client(&server.url(), &[DIGEST]).at(clock);
			let outcome = client.lookup(looking_up(&record())).await.outcome;
			assert!(
				matches!(
					outcome,
					Err(PushError::Transient(
						Transient::Tls | Transient::Gate(_)
					))
				),
				"{outcome:?}"
			);
			assert!(!server.paths().contains(&"/v1/lookup".to_owned()));
		}
	}
}

#[tokio::test]
async fn a_clock_outside_the_certificate_window_sends_nothing() {
	let clocks: [fn() -> i64; 2] = [|| now() - 2 * HOUR, || now() + 30 * DAY];
	for clock in clocks {
		let server = official_server(Attesting::default(), api).await;
		let client = official_client(&server.url(), &[DIGEST]).at(clock);
		assert_eq!(
			client.lookup(looking_up(&record())).await.outcome,
			Err(Transient::Tls.into())
		);
		assert!(server.paths().is_empty());
	}
}

#[tokio::test]
async fn every_failing_claim_after_the_gate_fails_verification() {
	let cases: [(Claim, Edit); 10] = [
		(Claim::Issuer, |claims| {
			claims["iss"] = json!("https://issuer.example");
		}),
		(Claim::SoftwareName, |claims| {
			claims["swname"] = json!("GCE");
		}),
		(Claim::DebugStatus, |claims| {
			claims["dbgstat"] = json!("enabled");
		}),
		(Claim::HardwareModel, |claims| {
			claims["hwmodel"] = json!("GCP_SHIELDED_VM");
		}),
		(Claim::SecureBoot, |claims| {
			claims["secboot"] = json!(false);
		}),
		(Claim::MemoryMonitoring, |claims| {
			set(
				claims,
				"/submods/confidential_space/monitoring_enabled/memory",
				json!(true),
			);
		}),
		(Claim::RestartPolicy, |claims| {
			set(claims, "/submods/container/restart_policy", json!("Never"));
		}),
		(Claim::ImageDigest, |claims| {
			set(claims, "/submods/container/image_digest", json!("latest"));
		}),
		(Claim::Nonce, |claims| {
			let tls = claims["eat_nonce"][0].clone();
			claims["eat_nonce"] = json!([tls]);
		}),
		(Claim::Nonce, |claims| {
			claims["eat_nonce"] = claims["eat_nonce"][0].clone();
		}),
	];
	for (claim, edit) in cases {
		fails_on_claim(claim, edit).await;
	}
}

async fn fails_on_claim(claim: Claim, edit: Edit) {
	let server = official_server(
		Attesting {
			edit,
			..Attesting::default()
		},
		api,
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(VerificationFailure::Claim(claim).into())
	);
	assert_eq!(server.paths(), ["/v1/attestation"], "{claim:?}");
}

#[tokio::test]
async fn a_container_override_fails_verification() {
	fails_on_claim(Claim::EnvOverride, |claims| {
		claims["submods"]["container"]["env_override"] =
			json!({"GODEBUG": "1"});
	})
	.await;
	fails_on_claim(Claim::CmdOverride, |claims| {
		claims["submods"]["container"]["cmd_override"] = json!(["--insecure"]);
	})
	.await;
}

#[tokio::test]
async fn a_captured_token_of_another_project_is_transient_and_nothing_more_is_sent(
) {
	let dev = Attesting {
		shape: debug_image_claims,
		digest: UNLISTED_DIGEST,
		edit: |claims| {
			set(claims, "/submods/gce/project_id", json!("another-project"));
		},
		..Attesting::default()
	};
	let server = official_server(dev, api).await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(GateFailure::ProjectId.into())
	);
	assert_eq!(server.paths(), ["/v1/attestation"]);
}

#[tokio::test]
async fn a_captured_debug_token_of_this_project_fails_verification() {
	let debug = Attesting {
		shape: debug_image_claims,
		..Attesting::default()
	};
	let server = official_server(debug, api).await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(VerificationFailure::Claim(Claim::DebugStatus).into())
	);
	assert_eq!(server.paths(), ["/v1/attestation"]);
}

#[tokio::test]
async fn the_captured_shape_with_production_differences_is_accepted_format_unverified(
) {
	let production = |digest| Attesting {
		shape: production_claims,
		digest,
		..Attesting::default()
	};
	let listed = official_server(production(DIGEST), api).await;
	let client = official_client(&listed.url(), &[DIGEST]);
	assert!(client.lookup(looking_up(&record())).await.outcome.is_ok());

	let unlisted = official_server(production(UNLISTED_DIGEST), api).await;
	let client = official_client(&unlisted.url(), &[DIGEST]);
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(VerificationFailure::DigestNotAllowed.into())
	);
}

#[tokio::test]
async fn a_keys_nonce_that_only_shares_the_prefix_fails_verification() {
	let server = official_server(
		Attesting {
			edit: |claims| {
				claims["eat_nonce"][1] = json!(tls_nonce(&[1; 32])
					.replace("push-tls-v1:", "push-keys-v1:"));
			},
			..Attesting::default()
		},
		api,
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert_eq!(
		client.lookup(looking_up(&record())).await.outcome,
		Err(VerificationFailure::KeysBinding.into())
	);
	assert!(!server.paths().contains(&"/v1/lookup".to_owned()));
}

fn without_stable(claims: &mut Value) {
	set(
		claims,
		"/submods/confidential_space/support_attributes",
		json!(["LATEST", "USABLE"]),
	);
}

async fn looked_up_without_stable(
	edit: Edit,
	approved: &[&str],
) -> (Result<(), PushError>, Vec<String>) {
	let server = official_server(
		Attesting {
			edit,
			..Attesting::default()
		},
		api,
	)
	.await;
	let client = official_client(&server.url(), approved);
	let outcome = client
		.lookup(looking_up(&record()))
		.await
		.outcome
		.map(|_| ());
	(outcome, server.paths())
}

#[tokio::test]
async fn a_token_without_stable_that_passes_every_other_check_pauses_and_sends_nothing(
) {
	let (outcome, paths) =
		looked_up_without_stable(without_stable, &[DIGEST]).await;
	assert_eq!(outcome, Err(PushError::Paused));
	assert!(!paths.contains(&"/v1/lookup".to_owned()), "{paths:?}");
}

#[tokio::test]
async fn a_token_without_stable_from_an_image_this_build_does_not_approve_is_outdated(
) {
	let (outcome, paths) =
		looked_up_without_stable(without_stable, &[NEXT_DIGEST]).await;
	assert_eq!(outcome, Err(VerificationFailure::DigestNotAllowed.into()));
	assert_eq!(paths, ["/v1/attestation"]);
}

#[tokio::test]
async fn a_token_without_stable_bound_to_other_keys_fails_verification() {
	let (outcome, paths) = looked_up_without_stable(
		|claims| {
			without_stable(claims);
			claims["eat_nonce"][1] =
				json!(tls_nonce(&[1; 32])
					.replace("push-tls-v1:", "push-keys-v1:"));
		},
		&[DIGEST],
	)
	.await;
	assert_eq!(outcome, Err(VerificationFailure::KeysBinding.into()));
	assert!(!paths.contains(&"/v1/lookup".to_owned()), "{paths:?}");
}

#[tokio::test]
async fn a_token_without_stable_that_fails_a_claim_fails_on_that_claim() {
	let (outcome, paths) = looked_up_without_stable(
		|claims| {
			without_stable(claims);
			claims["dbgstat"] = json!("enabled");
		},
		&[DIGEST],
	)
	.await;
	assert_eq!(
		outcome,
		Err(VerificationFailure::Claim(Claim::DebugStatus).into())
	);
	assert_eq!(paths, ["/v1/attestation"]);
}

#[tokio::test]
async fn a_genuine_token_passes_both_phases() {
	let server = official_server(
		Attesting {
			mint: token,
			..Attesting::default()
		},
		api,
	)
	.await;
	let client = official_client(&server.url(), &[DIGEST]);
	assert!(client.lookup(looking_up(&record())).await.outcome.is_ok());
}

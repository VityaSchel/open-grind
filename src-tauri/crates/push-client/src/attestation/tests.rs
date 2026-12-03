use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use boring2::sha::sha256;
use serde_json::{json, Value};

use super::claims::Attested;
use super::{single_nonce, tls_nonce, Gate, KEYS_NONCE_PREFIX};
use crate::error::{Claim, GateFailure};
use crate::test_support::{
	claims, debug_image_claims, ec_key, header, issue, mint, now, pki,
	production_claims, root_sha256, rsa_key, token, Claims, Issue, AUDIENCE,
	DAY, DIGEST, KEYS_NONCE, PROJECT, UNLISTED_DIGEST,
};

const HOUR: i64 = 3600;
const YEAR: i64 = 365 * DAY;

#[derive(Debug, PartialEq)]
enum Outcome {
	Gate(GateFailure),
	Claim(Claim),
	Attested(Attested),
	Unstable,
}

struct Judge {
	root_sha256: [u8; 32],
	tokens_from: i64,
	now: i64,
}

impl Default for Judge {
	fn default() -> Self {
		Judge {
			root_sha256: root_sha256(),
			tokens_from: 0,
			now: now(),
		}
	}
}

impl Judge {
	fn judge(&self, token: &str) -> Outcome {
		let admitted = Gate {
			root_sha256: &self.root_sha256,
			audience: AUDIENCE,
			project_id: PROJECT,
			tls_nonce: &tls_nonce(&[0; 32]),
			tokens_from: self.tokens_from,
			now: self.now,
		}
		.admit(token.as_bytes());
		match admitted {
			Err(failure) => Outcome::Gate(failure),
			Ok(gated) => match gated.attested() {
				Err(claim) => Outcome::Claim(claim),
				Ok(attested) if gated.stable() => Outcome::Attested(attested),
				Ok(_) => Outcome::Unstable,
			},
		}
	}
}

fn judged_at(token: &str, now: i64) -> Outcome {
	Judge {
		now,
		..Judge::default()
	}
	.judge(token)
}

fn judged(token: &str) -> Outcome {
	judged_at(token, now())
}

fn edited(edit: impl FnOnce(&mut Value)) -> Outcome {
	let mut claims = claims(Claims::default());
	edit(&mut claims);
	judged(&token(&claims))
}

fn set(claims: &mut Value, pointer: &str, value: Value) {
	*claims.pointer_mut(pointer).unwrap() = value;
}

fn remove(claims: &mut Value, parent: &str, name: &str) {
	claims
		.pointer_mut(parent)
		.unwrap()
		.as_object_mut()
		.unwrap()
		.remove(name);
}

fn spoil_everything_after_the_gate(claims: &mut Value) {
	claims["iss"] = json!("https://issuer.example");
	claims["swname"] = json!("GCE");
	claims["dbgstat"] = json!("enabled");
	claims["hwmodel"] = json!("GCP_SHIELDED_VM");
	claims["secboot"] = json!(false);
	set(claims, "/submods/container/restart_policy", json!("Never"));
	set(claims, "/submods/container/image_digest", json!("latest"));
}

fn gate_only(edit: impl FnOnce(&mut Value)) -> Outcome {
	edited(|claims| {
		spoil_everything_after_the_gate(claims);
		edit(claims);
	})
}

#[test]
fn a_genuine_token_attests_its_digest_and_keys_nonce() {
	assert_eq!(
		edited(|_| {}),
		Outcome::Attested(Attested {
			image_digest: DIGEST.to_owned(),
			keys_nonce: KEYS_NONCE.to_owned(),
		})
	);
}

#[test]
fn the_tls_nonce_is_the_base64url_sha256_of_the_spki() {
	let spki: Vec<u8> = (0..91).collect();
	let nonce = tls_nonce(&sha256(&spki));
	assert_eq!(
		nonce,
		"push-tls-v1:WNKUWbITCi4VElLUCLlebaxCTFZAYuuRHMdkQMuSbKA"
	);
	assert_eq!(nonce.len(), 55);
}

#[test]
fn anything_that_is_not_a_jwt_fails_the_gate() {
	let claims = URL_SAFE_NO_PAD.encode(claims(Claims::default()).to_string());
	let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256"}"#);
	for text in [
		String::new(),
		"<html>captive portal</html>".to_owned(),
		format!("{header}.{claims}"),
		format!("{header}.{claims}.sig.extra"),
		format!("{header}.{claims}.not base64!"),
		format!("{}.{claims}.", URL_SAFE_NO_PAD.encode("[]")),
		format!("{header}.{}.", URL_SAFE_NO_PAD.encode("\"text\"")),
		format!("{header}=.{claims}."),
	] {
		assert_eq!(
			judged(&text),
			Outcome::Gate(GateFailure::Malformed),
			"{text}"
		);
	}
	let binary = Gate {
		root_sha256: &root_sha256(),
		audience: AUDIENCE,
		project_id: PROJECT,
		tls_nonce: &tls_nonce(&[0; 32]),
		tokens_from: 0,
		now: now(),
	}
	.admit(&[0xff, 0xfe]);
	assert_eq!(binary.err(), Some(GateFailure::Malformed));
}

#[test]
fn only_rs256_tokens_pass_the_gate() {
	let pki = pki();
	let claims = claims(Claims::default());
	for alg in [
		json!("none"),
		json!("HS256"),
		json!("RS384"),
		json!("ES256"),
		Value::Null,
	] {
		let mut header = header(&[&pki.leaf, &pki.intermediate, &pki.root]);
		header["alg"] = alg.clone();
		assert_eq!(
			judged(&mint(&header, &claims, &pki.leaf_key)),
			Outcome::Gate(GateFailure::Algorithm),
			"{alg}"
		);
	}
}

#[test]
fn a_chain_ending_in_another_root_fails_the_root_pin() {
	let pki = pki();
	let other_root = issue(Issue {
		authority: true,
		..Issue::new("Test Attestation Root", &pki.root_key)
	});
	let token = mint(
		&header(&[&pki.leaf, &pki.intermediate, &other_root]),
		&claims(Claims::default()),
		&pki.leaf_key,
	);
	assert_eq!(judged(&token), Outcome::Gate(GateFailure::AttestationRoot));
}

#[test]
fn a_complete_chain_of_another_authority_fails_the_root_pin() {
	let root_key = ec_key();
	let root = issue(Issue {
		authority: true,
		..Issue::new("Test Attestation Root", &root_key)
	});
	let intermediate_key = ec_key();
	let intermediate = issue(Issue {
		issuer: Some((&root, &root_key)),
		authority: true,
		..Issue::new("Test Attestation Intermediate", &intermediate_key)
	});
	let leaf_key = rsa_key();
	let leaf = issue(Issue {
		issuer: Some((&intermediate, &intermediate_key)),
		..Issue::new("Signer", &leaf_key)
	});
	let token = mint(
		&header(&[&leaf, &intermediate, &root]),
		&claims(Claims::default()),
		&leaf_key,
	);
	assert_eq!(judged(&token), Outcome::Gate(GateFailure::AttestationRoot));
}

#[test]
fn the_x5c_holds_exactly_leaf_intermediate_and_root() {
	let pki = pki();
	let claims = claims(Claims::default());
	for chain in [
		vec![&pki.leaf, &pki.root],
		vec![&pki.leaf, &pki.intermediate, &pki.intermediate, &pki.root],
		vec![&pki.intermediate, &pki.leaf, &pki.root],
	] {
		assert_eq!(
			judged(&mint(&header(&chain), &claims, &pki.leaf_key)),
			Outcome::Gate(GateFailure::CertificateChain)
		);
	}
	let mut missing = header(&[&pki.leaf, &pki.intermediate, &pki.root]);
	missing.as_object_mut().unwrap().remove("x5c");
	assert_eq!(
		judged(&mint(&missing, &claims, &pki.leaf_key)),
		Outcome::Gate(GateFailure::CertificateChain)
	);
}

#[test]
fn x5c_entries_are_standard_base64() {
	let pki = pki();
	let encode = |engine: &dyn Fn(Vec<u8>) -> String| -> Vec<String> {
		[&pki.leaf, &pki.intermediate, &pki.root]
			.iter()
			.map(|certificate| engine(certificate.to_der().unwrap()))
			.collect()
	};
	let url_safe = encode(&|der| URL_SAFE_NO_PAD.encode(der));
	assert_ne!(url_safe, encode(&|der| STANDARD.encode(der)));
	let header = json!({"alg": "RS256", "x5c": url_safe});
	assert_eq!(
		judged(&mint(&header, &claims(Claims::default()), &pki.leaf_key)),
		Outcome::Gate(GateFailure::CertificateChain)
	);
}

#[test]
fn a_leaf_issued_straight_by_the_root_fails_the_gate() {
	let pki = pki();
	let leaf_key = rsa_key();
	let leaf = issue(Issue {
		issuer: Some((&pki.root, &pki.root_key)),
		..Issue::new("Shortcut Signer", &leaf_key)
	});
	let token = mint(
		&header(&[&leaf, &pki.intermediate, &pki.root]),
		&claims(Claims::default()),
		&leaf_key,
	);
	assert_eq!(judged(&token), Outcome::Gate(GateFailure::CertificateChain));
}

#[test]
fn an_intermediate_from_another_root_fails_the_gate() {
	let pki = pki();
	let rogue_root_key = ec_key();
	let rogue_root = issue(Issue {
		authority: true,
		..Issue::new("Rogue Root", &rogue_root_key)
	});
	let rogue_intermediate_key = ec_key();
	let rogue_intermediate = issue(Issue {
		issuer: Some((&rogue_root, &rogue_root_key)),
		authority: true,
		..Issue::new("Test Attestation Intermediate", &rogue_intermediate_key)
	});
	let leaf = issue(Issue {
		issuer: Some((&rogue_intermediate, &rogue_intermediate_key)),
		..Issue::new("Rogue Signer", &pki.leaf_key)
	});
	let token = mint(
		&header(&[&leaf, &rogue_intermediate, &pki.root]),
		&claims(Claims::default()),
		&pki.leaf_key,
	);
	assert_eq!(judged(&token), Outcome::Gate(GateFailure::CertificateChain));
}

#[test]
fn an_intermediate_that_is_not_a_ca_cannot_issue_the_leaf() {
	let pki = pki();
	let plain_key = ec_key();
	let plain = issue(Issue {
		issuer: Some((&pki.root, &pki.root_key)),
		..Issue::new("Not A CA", &plain_key)
	});
	let leaf = issue(Issue {
		issuer: Some((&plain, &plain_key)),
		..Issue::new("Signer", &pki.leaf_key)
	});
	let token = mint(
		&header(&[&leaf, &plain, &pki.root]),
		&claims(Claims::default()),
		&pki.leaf_key,
	);
	assert_eq!(judged(&token), Outcome::Gate(GateFailure::CertificateChain));
}

type Window = (i64, i64);

fn with_chain_windows([leaf, intermediate, root]: [Window; 3]) -> Outcome {
	let pki = pki();
	let root = issue(Issue {
		authority: true,
		valid: root,
		..Issue::new("Windowed Root", &pki.root_key)
	});
	let intermediate = issue(Issue {
		issuer: Some((&root, &pki.root_key)),
		authority: true,
		valid: intermediate,
		..Issue::new("Windowed Intermediate", &pki.intermediate_key)
	});
	let leaf = issue(Issue {
		issuer: Some((&intermediate, &pki.intermediate_key)),
		valid: leaf,
		..Issue::new("Windowed Signer", &pki.leaf_key)
	});
	let token = mint(
		&header(&[&leaf, &intermediate, &root]),
		&claims(Claims::default()),
		&pki.leaf_key,
	);
	Judge {
		root_sha256: sha256(&root.to_der().unwrap()),
		..Judge::default()
	}
	.judge(&token)
}

#[test]
fn each_chain_certificate_outside_its_own_window_fails_the_gate() {
	let current = (now() - DAY, now() + DAY);
	assert!(matches!(
		with_chain_windows([current; 3]),
		Outcome::Attested(_)
	));
	for position in 0..3 {
		for window in [
			(now() - 30 * DAY, now() - HOUR),
			(now() + HOUR, now() + 30 * DAY),
		] {
			let mut windows = [current; 3];
			windows[position] = window;
			assert_eq!(
				with_chain_windows(windows),
				Outcome::Gate(GateFailure::CertificateChain),
				"{position} {window:?}"
			);
		}
	}
}

#[test]
fn the_chain_is_judged_by_the_given_clock() {
	let later = now() + 2 * YEAR;
	let token = token(&claims(Claims {
		issued: later,
		..Claims::default()
	}));
	assert_eq!(
		judged_at(&token, later),
		Outcome::Gate(GateFailure::CertificateChain)
	);
}

#[test]
fn a_signer_without_an_rsa_key_fails_the_gate() {
	let pki = pki();
	let ec_leaf_key = ec_key();
	let leaf = issue(Issue {
		issuer: Some((&pki.intermediate, &pki.intermediate_key)),
		..Issue::new("EC Signer", &ec_leaf_key)
	});
	let token = mint(
		&header(&[&leaf, &pki.intermediate, &pki.root]),
		&claims(Claims::default()),
		&ec_leaf_key,
	);
	assert_eq!(judged(&token), Outcome::Gate(GateFailure::CertificateChain));
}

#[test]
fn a_token_signed_by_any_other_key_fails_the_gate() {
	let pki = pki();
	let token = mint(
		&header(&[&pki.leaf, &pki.intermediate, &pki.root]),
		&claims(Claims::default()),
		&rsa_key(),
	);
	assert_eq!(judged(&token), Outcome::Gate(GateFailure::Signature));
}

#[test]
fn an_edited_claim_or_signature_fails_the_gate() {
	let genuine = token(&claims(Claims::default()));
	let mut parts: Vec<&str> = genuine.split('.').collect();
	let forged = URL_SAFE_NO_PAD.encode(
		claims(Claims {
			digest: "sha256:9999999999999999999999999999999999999999999999999999999999999999",
			..Claims::default()
		})
		.to_string(),
	);
	parts[1] = &forged;
	assert_eq!(
		judged(&parts.join(".")),
		Outcome::Gate(GateFailure::Signature)
	);
	let (signed, signature) = genuine.rsplit_once('.').unwrap();
	let mut signature = URL_SAFE_NO_PAD.decode(signature).unwrap();
	signature[100] ^= 1;
	let flipped = format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature));
	assert_eq!(judged(&flipped), Outcome::Gate(GateFailure::Signature));
}

#[test]
fn the_audience_must_name_this_server() {
	for audience in [
		json!("https://sts.googleapis.com"),
		json!("https://push.opengrind.org/"),
		json!(["https://other.example"]),
		Value::Null,
	] {
		assert_eq!(
			gate_only(|claims| claims["aud"] = audience.clone()),
			Outcome::Gate(GateFailure::Audience),
			"{audience}"
		);
	}
	assert!(matches!(
		edited(|claims| {
			claims["aud"] = json!(["https://other.example", AUDIENCE]);
		}),
		Outcome::Attested(_)
	));
}

#[test]
fn another_project_never_reaches_the_claims_even_when_they_are_all_bad() {
	assert_eq!(
		gate_only(|claims| {
			set(claims, "/submods/gce/project_id", json!("someone-else"));
		}),
		Outcome::Gate(GateFailure::ProjectId)
	);
	assert_eq!(
		gate_only(|claims| remove(claims, "/submods", "gce")),
		Outcome::Gate(GateFailure::ProjectId)
	);
}

#[test]
fn the_tls_nonce_must_match_this_connection_exactly_once() {
	let tls = tls_nonce(&[0; 32]);
	let other = tls_nonce(&[1; 32]);
	for nonces in [
		json!([other, KEYS_NONCE]),
		json!([KEYS_NONCE]),
		json!([tls, other, KEYS_NONCE]),
		json!([tls, tls, KEYS_NONCE]),
		json!(other),
		json!(KEYS_NONCE),
		json!(7),
		json!({"0": tls}),
		json!([[tls]]),
		json!([]),
		Value::Null,
	] {
		assert_eq!(
			gate_only(|claims| claims["eat_nonce"] = nonces.clone()),
			Outcome::Gate(GateFailure::TlsBinding),
			"{nonces}"
		);
	}
	assert!(matches!(
		edited(|claims| {
			claims["eat_nonce"] = json!([KEYS_NONCE, "ekm-v1:abcdefgh", tls]);
		}),
		Outcome::Attested(_)
	));
}

#[test]
fn a_nonce_given_as_a_string_is_a_list_of_one() {
	let tls = tls_nonce(&[0; 32]);
	assert_eq!(
		edited(|claims| claims["eat_nonce"] = json!(tls)),
		Outcome::Claim(Claim::Nonce)
	);
	assert_eq!(
		gate_only(|claims| claims["eat_nonce"] = json!(tls)),
		Outcome::Claim(Claim::Issuer)
	);
	let keys = json!({"eat_nonce": KEYS_NONCE});
	assert_eq!(single_nonce(&keys, KEYS_NONCE_PREFIX), Some(KEYS_NONCE));
	let tls = json!({"eat_nonce": tls});
	assert_eq!(single_nonce(&tls, KEYS_NONCE_PREFIX), None);
}

fn floored(tokens_from: i64, now: i64, issued: i64) -> Outcome {
	let mut claims = claims(Claims::default());
	spoil_everything_after_the_gate(&mut claims);
	claims["iat"] = json!(issued);
	Judge {
		tokens_from,
		now,
		..Judge::default()
	}
	.judge(&token(&claims))
}

#[test]
fn a_clock_or_token_before_the_floor_fails_the_gate() {
	let floor = now();
	let below = Outcome::Gate(GateFailure::BeforeFloor);
	assert_eq!(floored(floor, floor - 1, floor), below);
	assert_eq!(floored(floor, floor, floor - 1), below);
	assert_eq!(floored(floor, floor - 1, floor - 1), below);
	assert_eq!(floored(floor, floor + HOUR / 2, floor - 1), below);
}

#[test]
fn a_clock_and_token_at_the_floor_pass_the_gate() {
	let floor = now();
	for (now, issued) in [
		(floor, floor),
		(floor + 1, floor),
		(floor, floor + 1),
		(floor + 1, floor + 1),
	] {
		assert_eq!(
			floored(floor, now, issued),
			Outcome::Claim(Claim::Issuer),
			"{now} {issued}"
		);
	}
}

#[test]
fn extreme_floors_neither_overflow_nor_reach_the_claims() {
	let now = now();
	let below = Outcome::Gate(GateFailure::BeforeFloor);
	assert_eq!(floored(i64::MAX, now, now), below);
	for floor in [i64::MIN, 0, 1] {
		assert_eq!(floored(floor, now, now), Outcome::Claim(Claim::Issuer));
	}
	for floor in [i64::MIN, 0, now, i64::MAX] {
		for (clock, issued) in [
			(i64::MIN, now),
			(i64::MAX, now),
			(now, i64::MIN),
			(now, i64::MAX),
			(i64::MIN, i64::MIN),
			(i64::MAX, i64::MAX),
		] {
			assert!(
				matches!(floored(floor, clock, issued), Outcome::Gate(_)),
				"{floor} {clock} {issued}"
			);
		}
	}
}

#[test]
fn expiry_allows_five_minutes_of_clock_skew() {
	assert!(matches!(
		edited(|claims| claims["exp"] = json!(now() - 290)),
		Outcome::Attested(_)
	));
	for expired in [json!(now() - 310), json!("tomorrow"), Value::Null] {
		assert_eq!(
			gate_only(|claims| claims["exp"] = expired.clone()),
			Outcome::Gate(GateFailure::Expired),
			"{expired}"
		);
	}
	assert!(matches!(
		edited(|claims| claims["exp"] = json!(i64::MAX)),
		Outcome::Attested(_)
	));
}

#[test]
fn not_before_allows_five_minutes_of_clock_skew() {
	assert!(matches!(
		edited(|claims| claims["nbf"] = json!(now() + 290)),
		Outcome::Attested(_)
	));
	assert_eq!(
		gate_only(|claims| claims["nbf"] = json!(now() + 310)),
		Outcome::Gate(GateFailure::NotYetValid)
	);
	assert_eq!(
		gate_only(|claims| remove(claims, "", "nbf")),
		Outcome::Gate(GateFailure::NotYetValid)
	);
}

#[test]
fn a_token_is_at_most_two_hours_old_and_not_from_the_future() {
	let issued = |issued: i64| {
		edited(|claims| {
			claims["iat"] = json!(issued);
			claims["exp"] = json!(now() + HOUR);
		})
	};
	assert!(matches!(
		issued(now() - 2 * HOUR + 10),
		Outcome::Attested(_)
	));
	for bad in [now() - 2 * HOUR - 10, now() + 310, i64::MIN, i64::MAX] {
		assert_eq!(
			gate_only(|claims| {
				claims["iat"] = json!(bad);
				claims["exp"] = json!(now() + HOUR);
			}),
			Outcome::Gate(GateFailure::IssuedAt),
			"{bad}"
		);
	}
	assert_eq!(
		gate_only(|claims| remove(claims, "", "iat")),
		Outcome::Gate(GateFailure::IssuedAt)
	);
}

#[test]
fn a_wrong_clock_in_either_direction_only_ever_fails_the_gate() {
	let mut claims = claims(Claims::default());
	spoil_everything_after_the_gate(&mut claims);
	let spoiled = token(&claims);
	for skew in [
		-10 * YEAR,
		-YEAR,
		-DAY,
		-3 * HOUR,
		-310,
		HOUR + 310,
		3 * HOUR,
		DAY,
		YEAR,
		10 * YEAR,
		-now(),
		i64::MAX / 2,
	] {
		assert!(
			matches!(
				judged_at(&spoiled, now().saturating_add(skew)),
				Outcome::Gate(_)
			),
			"{skew}"
		);
	}
	assert!(matches!(judged(&spoiled), Outcome::Claim(_)));
}

#[test]
fn the_issuer_must_be_google_cloud_attestation() {
	for issuer in [
		json!("https://portal.trustauthority.intel.com"),
		Value::Null,
	] {
		assert_eq!(
			edited(|claims| claims["iss"] = issuer.clone()),
			Outcome::Claim(Claim::Issuer)
		);
	}
}

#[test]
fn the_image_must_be_a_production_confidential_space_on_amd_sev() {
	assert_eq!(
		edited(|claims| claims["swname"] = json!("GCE")),
		Outcome::Claim(Claim::SoftwareName)
	);
	assert_eq!(
		edited(|claims| claims["dbgstat"] = json!("enabled")),
		Outcome::Claim(Claim::DebugStatus)
	);
	for model in ["GCP_INTEL_TDX", "GCP_AMD_SEV_ES", "GCP_SHIELDED_VM"] {
		assert_eq!(
			edited(|claims| claims["hwmodel"] = json!(model)),
			Outcome::Claim(Claim::HardwareModel)
		);
	}
	for secboot in [json!(false), json!("true"), Value::Null] {
		assert_eq!(
			edited(|claims| claims["secboot"] = secboot.clone()),
			Outcome::Claim(Claim::SecureBoot)
		);
	}
}

fn unstable(claims: &mut Value) {
	set(
		claims,
		"/submods/confidential_space/support_attributes",
		json!(["LATEST", "USABLE"]),
	);
}

#[test]
fn an_image_without_stable_passes_every_claim_but_reads_unstable() {
	assert_eq!(edited(unstable), Outcome::Unstable);
	for attributes in
		[json!([]), json!("STABLE"), json!(["stable"]), Value::Null]
	{
		assert_eq!(
			edited(|claims| set(
				claims,
				"/submods/confidential_space/support_attributes",
				attributes.clone()
			)),
			Outcome::Unstable,
			"{attributes}"
		);
	}
	assert_eq!(
		edited(|claims| remove(
			claims,
			"/submods/confidential_space",
			"support_attributes"
		)),
		Outcome::Unstable
	);
}

type ClaimEdit = fn(&mut Value);

#[test]
fn an_image_without_stable_that_fails_another_claim_reports_that_claim() {
	let failures: [(Claim, ClaimEdit); 9] = [
		(Claim::SoftwareName, |claims| {
			claims["swname"] = json!("GCE")
		}),
		(Claim::DebugStatus, |claims| {
			claims["dbgstat"] = json!("enabled")
		}),
		(Claim::HardwareModel, |claims| {
			claims["hwmodel"] = json!("GCP_INTEL_TDX")
		}),
		(Claim::SecureBoot, |claims| claims["secboot"] = json!(false)),
		(Claim::MemoryMonitoring, |claims| {
			set(
				claims,
				"/submods/confidential_space/monitoring_enabled/memory",
				json!(true),
			)
		}),
		(Claim::RestartPolicy, |claims| {
			set(claims, "/submods/container/restart_policy", json!("Never"))
		}),
		(Claim::EnvOverride, |claims| {
			claims["submods"]["container"]["env_override"] = json!({"A": "1"})
		}),
		(Claim::CmdOverride, |claims| {
			claims["submods"]["container"]["cmd_override"] = json!(["sh"])
		}),
		(Claim::ImageDigest, |claims| {
			set(claims, "/submods/container/image_digest", json!("latest"))
		}),
	];
	for (claim, fail) in failures {
		assert_eq!(
			edited(|claims| {
				unstable(claims);
				fail(claims);
			}),
			Outcome::Claim(claim),
			"{claim:?}"
		);
	}
}

#[test]
fn the_image_must_have_memory_monitoring_off() {
	assert_eq!(
		edited(|claims| set(
			claims,
			"/submods/confidential_space/monitoring_enabled/memory",
			json!(true)
		)),
		Outcome::Claim(Claim::MemoryMonitoring)
	);
	assert_eq!(
		edited(|claims| remove(
			claims,
			"/submods/confidential_space",
			"monitoring_enabled"
		)),
		Outcome::Claim(Claim::MemoryMonitoring)
	);
}

#[test]
fn the_container_must_restart_always() {
	for policy in ["Never", "OnFailure"] {
		assert_eq!(
			edited(|claims| set(
				claims,
				"/submods/container/restart_policy",
				json!(policy)
			)),
			Outcome::Claim(Claim::RestartPolicy)
		);
	}
}

const OVERRIDES: [(&str, Claim); 2] = [
	("env_override", Claim::EnvOverride),
	("cmd_override", Claim::CmdOverride),
];

fn overridden(name: &str, value: Value) -> Outcome {
	edited(|claims| claims["submods"]["container"][name] = value)
}

fn captured(edit: impl FnOnce(&mut Value)) -> Outcome {
	let mut claims = debug_image_claims(Claims {
		digest: UNLISTED_DIGEST,
		..Claims::default()
	});
	edit(&mut claims);
	judged(&token(&claims))
}

fn as_production(edit: impl FnOnce(&mut Value)) -> Outcome {
	let mut claims = production_claims(Claims::default());
	edit(&mut claims);
	judged(&token(&claims))
}

#[test]
fn the_captured_shape_with_production_differences_passes_format_unverified() {
	assert_eq!(
		as_production(|_| {}),
		Outcome::Attested(Attested {
			image_digest: DIGEST.to_owned(),
			keys_nonce: KEYS_NONCE.to_owned(),
		})
	);
}

#[test]
fn a_debug_image_as_captured_fails_on_its_debug_claims() {
	assert_eq!(captured(|_| {}), Outcome::Claim(Claim::DebugStatus));
	assert_eq!(
		captured(|claims| claims["dbgstat"] = json!("disabled-since-boot")),
		Outcome::Unstable
	);
	assert_eq!(
		captured(|claims| {
			claims["submods"]["confidential_space"]["support_attributes"] =
				json!(["STABLE"]);
		}),
		Outcome::Claim(Claim::DebugStatus)
	);
}

#[test]
fn a_captured_token_of_another_project_never_reaches_its_claims() {
	let dev = debug_image_claims(Claims::default());
	assert_eq!(dev["aud"], AUDIENCE);
	for project in [json!("another-project"), json!(""), Value::Null] {
		assert_eq!(
			captured(|claims| {
				set(claims, "/submods/gce/project_id", project.clone());
			}),
			Outcome::Gate(GateFailure::ProjectId),
			"{project}"
		);
	}
}

#[test]
fn an_absent_override_is_accepted() {
	let dev = debug_image_claims(Claims::default());
	for (name, _) in OVERRIDES {
		let pointer = format!("/submods/container/{name}");
		assert_eq!(dev.pointer(&pointer), None);
	}
	assert!(matches!(as_production(|_| {}), Outcome::Attested(_)));
}

#[test]
fn the_images_own_env_and_args_are_not_overrides() {
	let dev = debug_image_claims(Claims::default());
	let container = &dev["submods"]["container"];
	assert_eq!(container["env"].as_object().unwrap().len(), 3);
	assert_eq!(container["args"].as_array().unwrap().len(), 1);
	assert!(matches!(
		as_production(|claims| {
			claims["submods"]["container"]["env"]["GODEBUG"] = json!("1");
			claims["submods"]["container"]["args"] = json!(["/a", "--b"]);
		}),
		Outcome::Attested(_)
	));
}

#[test]
fn the_software_version_is_not_checked() {
	let dev = debug_image_claims(Claims::default());
	for fixture in [&dev, &claims(Claims::default())] {
		let [Value::String(_)] =
			fixture["swversion"].as_array().unwrap().as_slice()
		else {
			panic!("swversion is one string in a list");
		};
	}
	for version in [json!(["1"]), json!([]), json!("1"), Value::Null] {
		assert!(matches!(
			as_production(|claims| claims["swversion"] = version),
			Outcome::Attested(_)
		));
	}
}

#[test]
fn a_null_override_is_accepted_format_unverified() {
	for (name, _) in OVERRIDES {
		assert!(matches!(
			overridden(name, Value::Null),
			Outcome::Attested(_)
		));
	}
}

#[test]
fn an_empty_object_override_is_accepted_format_unverified() {
	for (name, _) in OVERRIDES {
		assert!(matches!(overridden(name, json!({})), Outcome::Attested(_)));
	}
}

#[test]
fn an_empty_array_override_is_accepted_format_unverified() {
	for (name, _) in OVERRIDES {
		assert!(matches!(overridden(name, json!([])), Outcome::Attested(_)));
	}
}

#[test]
fn a_non_empty_override_fails_its_own_claim() {
	for (name, claim) in OVERRIDES {
		for filled in [
			json!({"GODEBUG": "1"}),
			json!({"": ""}),
			json!({"GODEBUG": null}),
			json!(["--insecure"]),
			json!([""]),
			json!([null]),
			json!([[]]),
		] {
			assert_eq!(
				overridden(name, filled.clone()),
				Outcome::Claim(claim),
				"{name} {filled}"
			);
		}
	}
}

#[test]
fn an_override_of_the_wrong_type_fails_its_own_claim() {
	for (name, claim) in OVERRIDES {
		for wrong in [
			json!(""),
			json!("GODEBUG=1"),
			json!(false),
			json!(true),
			json!(0),
			json!(1.5),
		] {
			assert_eq!(
				overridden(name, wrong.clone()),
				Outcome::Claim(claim),
				"{name} {wrong}"
			);
		}
	}
}

#[test]
fn the_image_digest_is_read_as_sha256_hex() {
	for digest in [json!("sha256:abc"), json!(["sha256:1111"]), Value::Null] {
		assert_eq!(
			edited(|claims| set(
				claims,
				"/submods/container/image_digest",
				digest.clone()
			)),
			Outcome::Claim(Claim::ImageDigest)
		);
	}
}

#[test]
fn exactly_one_keys_nonce_is_required_after_the_gate() {
	let tls = tls_nonce(&[0; 32]);
	for nonces in [json!([tls]), json!([tls, KEYS_NONCE, KEYS_NONCE])] {
		assert_eq!(
			edited(|claims| claims["eat_nonce"] = nonces.clone()),
			Outcome::Claim(Claim::Nonce),
			"{nonces}"
		);
	}
}

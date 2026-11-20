use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use boring2::sha::sha256;
use serde_json::{json, Value};

use super::{tls_nonce, verify, Attested, Expectations};
use crate::error::{Claim, PushError, Transient, VerificationFailure};
use crate::test_support::{
	claims, ec_key, header, issue, mint, now, pki, root_sha256, rsa_key, token,
	Claims, Issue, AUDIENCE, DAY, DIGEST, KEYS_NONCE, PROJECT,
};

fn verified(token: &str) -> Result<Attested, PushError> {
	verify(
		token,
		&Expectations {
			root_sha256: &root_sha256(),
			audience: AUDIENCE,
			project_id: PROJECT,
			now: now(),
		},
	)
}

fn edited(edit: impl FnOnce(&mut Value)) -> Result<Attested, PushError> {
	let mut claims = claims(Claims::default());
	edit(&mut claims);
	verified(&token(&claims))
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

fn claim(claim: Claim) -> Result<Attested, PushError> {
	Err(claim.into())
}

fn failure(failure: VerificationFailure) -> Result<Attested, PushError> {
	Err(failure.into())
}

#[test]
fn a_genuine_token_attests_its_digest_and_both_nonces() {
	assert_eq!(
		edited(|_| {}),
		Ok(Attested {
			image_digest: DIGEST.to_owned(),
			tls_nonce: tls_nonce(&[0; 32]),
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
fn anything_that_is_not_a_jwt_is_transient() {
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
			verified(&text),
			Err(Transient::MalformedResponse.into()),
			"{text}"
		);
	}
}

#[test]
fn only_rs256_tokens_are_accepted() {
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
			verified(&mint(&header, &claims, &pki.leaf_key)),
			failure(VerificationFailure::Algorithm),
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
	assert_eq!(
		verified(&token),
		failure(VerificationFailure::AttestationRoot)
	);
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
			verified(&mint(&header(&chain), &claims, &pki.leaf_key)),
			failure(VerificationFailure::CertificateChain)
		);
	}
	let mut missing = header(&[&pki.leaf, &pki.intermediate, &pki.root]);
	missing.as_object_mut().unwrap().remove("x5c");
	assert_eq!(
		verified(&mint(&missing, &claims, &pki.leaf_key)),
		failure(VerificationFailure::CertificateChain)
	);
}

#[test]
fn x5c_entries_are_standard_base64() {
	let pki = pki();
	let x5c: Vec<String> = [&pki.leaf, &pki.intermediate, &pki.root]
		.iter()
		.map(|certificate| {
			URL_SAFE_NO_PAD.encode(certificate.to_der().unwrap())
		})
		.collect();
	let standard: Vec<String> = [&pki.leaf, &pki.intermediate, &pki.root]
		.iter()
		.map(|certificate| STANDARD.encode(certificate.to_der().unwrap()))
		.collect();
	assert_ne!(x5c, standard);
	let header = json!({"alg": "RS256", "x5c": x5c});
	assert_eq!(
		verified(&mint(&header, &claims(Claims::default()), &pki.leaf_key)),
		Err(VerificationFailure::CertificateChain.into())
	);
}

#[test]
fn a_leaf_issued_straight_by_the_root_is_refused() {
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
	assert_eq!(
		verified(&token),
		failure(VerificationFailure::CertificateChain)
	);
}

#[test]
fn an_intermediate_from_another_root_is_refused() {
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
	assert_eq!(
		verified(&token),
		failure(VerificationFailure::CertificateChain)
	);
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
	assert_eq!(
		verified(&token),
		failure(VerificationFailure::CertificateChain)
	);
}

#[test]
fn a_leaf_outside_its_validity_is_refused() {
	let pki = pki();
	for valid in [
		(now() - 30 * DAY, now() - DAY),
		(now() + DAY, now() + 30 * DAY),
	] {
		let leaf = issue(Issue {
			issuer: Some((&pki.intermediate, &pki.intermediate_key)),
			valid,
			..Issue::new("Signer", &pki.leaf_key)
		});
		let token = mint(
			&header(&[&leaf, &pki.intermediate, &pki.root]),
			&claims(Claims::default()),
			&pki.leaf_key,
		);
		assert_eq!(
			verified(&token),
			failure(VerificationFailure::CertificateChain)
		);
	}
}

#[test]
fn a_leaf_without_an_rsa_key_is_refused() {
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
	assert_eq!(
		verified(&token),
		failure(VerificationFailure::CertificateChain)
	);
}

#[test]
fn a_token_signed_by_any_other_key_is_refused() {
	let pki = pki();
	let token = mint(
		&header(&[&pki.leaf, &pki.intermediate, &pki.root]),
		&claims(Claims::default()),
		&rsa_key(),
	);
	assert_eq!(verified(&token), failure(VerificationFailure::Signature));
}

#[test]
fn an_edited_claim_breaks_the_signature() {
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
		verified(&parts.join(".")),
		failure(VerificationFailure::Signature)
	);
	let mut signature = URL_SAFE_NO_PAD
		.decode(genuine.rsplit_once('.').unwrap().1)
		.unwrap();
	signature[100] ^= 1;
	let flipped = format!(
		"{}.{}",
		genuine.rsplit_once('.').unwrap().0,
		URL_SAFE_NO_PAD.encode(signature)
	);
	assert_eq!(verified(&flipped), failure(VerificationFailure::Signature));
}

#[test]
fn the_issuer_must_be_google_cloud_attestation() {
	for issuer in [
		json!("https://portal.trustauthority.intel.com"),
		json!(null),
	] {
		assert_eq!(
			edited(|claims| claims["iss"] = issuer.clone()),
			claim(Claim::Issuer)
		);
	}
}

#[test]
fn the_audience_must_name_this_server() {
	assert_eq!(
		edited(|claims| claims["aud"] = json!("https://sts.googleapis.com")),
		claim(Claim::Audience)
	);
	assert_eq!(
		edited(|claims| claims["aud"] = json!("https://push.opengrind.org/")),
		claim(Claim::Audience)
	);
	assert_eq!(
		edited(|claims| claims["aud"] = json!(["https://other.example"])),
		claim(Claim::Audience)
	);
	assert!(edited(
		|claims| claims["aud"] = json!(["https://other.example", AUDIENCE])
	)
	.is_ok());
}

#[test]
fn expiry_allows_five_minutes_of_clock_skew() {
	assert!(edited(|claims| claims["exp"] = json!(now() - 290)).is_ok());
	assert_eq!(
		edited(|claims| claims["exp"] = json!(now() - 310)),
		claim(Claim::Expired)
	);
	assert_eq!(
		edited(|claims| claims["exp"] = json!("tomorrow")),
		claim(Claim::Expired)
	);
}

#[test]
fn not_before_allows_five_minutes_of_clock_skew() {
	assert!(edited(|claims| claims["nbf"] = json!(now() + 290)).is_ok());
	assert_eq!(
		edited(|claims| claims["nbf"] = json!(now() + 310)),
		claim(Claim::NotYetValid)
	);
	assert_eq!(
		edited(|claims| remove(claims, "", "nbf")),
		claim(Claim::NotYetValid)
	);
}

#[test]
fn a_token_is_at_most_two_hours_old_and_not_from_the_future() {
	let age = |issued: i64| {
		edited(|claims| {
			claims["iat"] = json!(issued);
			claims["nbf"] = json!(issued);
		})
	};
	assert!(age(now() - 2 * 3600 + 10).is_ok());
	assert_eq!(age(now() - 2 * 3600 - 10), claim(Claim::IssuedAt));
	assert_eq!(age(now() + 310), claim(Claim::NotYetValid));
	assert_eq!(
		edited(|claims| claims["iat"] = json!(now() + 310)),
		claim(Claim::IssuedAt)
	);
	assert_eq!(
		edited(|claims| claims["iat"] = json!(i64::MIN)),
		claim(Claim::IssuedAt)
	);
	assert!(edited(|claims| claims["exp"] = json!(i64::MAX)).is_ok());
}

#[test]
fn the_image_must_be_a_production_confidential_space_on_amd_sev() {
	assert_eq!(
		edited(|claims| claims["swname"] = json!("GCE")),
		claim(Claim::SoftwareName)
	);
	assert_eq!(
		edited(|claims| claims["dbgstat"] = json!("enabled")),
		claim(Claim::DebugStatus)
	);
	for model in ["GCP_INTEL_TDX", "GCP_AMD_SEV_ES", "GCP_SHIELDED_VM"] {
		assert_eq!(
			edited(|claims| claims["hwmodel"] = json!(model)),
			claim(Claim::HardwareModel)
		);
	}
	for secboot in [json!(false), json!("true"), Value::Null] {
		assert_eq!(
			edited(|claims| claims["secboot"] = secboot.clone()),
			claim(Claim::SecureBoot)
		);
	}
}

#[test]
fn the_image_must_be_stable_with_memory_monitoring_off() {
	assert_eq!(
		edited(|claims| set(
			claims,
			"/submods/confidential_space/support_attributes",
			json!(["LATEST", "USABLE"])
		)),
		claim(Claim::SupportAttributes)
	);
	assert_eq!(
		edited(|claims| remove(
			claims,
			"/submods/confidential_space",
			"support_attributes"
		)),
		claim(Claim::SupportAttributes)
	);
	assert_eq!(
		edited(|claims| set(
			claims,
			"/submods/confidential_space/monitoring_enabled/memory",
			json!(true)
		)),
		claim(Claim::MemoryMonitoring)
	);
	assert_eq!(
		edited(|claims| remove(
			claims,
			"/submods/confidential_space",
			"monitoring_enabled"
		)),
		claim(Claim::MemoryMonitoring)
	);
}

#[test]
fn the_container_must_restart_always_in_the_expected_project() {
	for policy in ["Never", "OnFailure"] {
		assert_eq!(
			edited(|claims| set(
				claims,
				"/submods/container/restart_policy",
				json!(policy)
			)),
			claim(Claim::RestartPolicy)
		);
	}
	assert_eq!(
		edited(|claims| set(
			claims,
			"/submods/gce/project_id",
			json!("someone-else")
		)),
		claim(Claim::ProjectId)
	);
	assert_eq!(
		edited(|claims| remove(claims, "/submods", "gce")),
		claim(Claim::ProjectId)
	);
}

#[test]
fn the_image_digest_is_read_as_sha256_hex_format_unverified() {
	for digest in [json!("sha256:abc"), json!(["sha256:1111"]), Value::Null] {
		assert_eq!(
			edited(|claims| set(
				claims,
				"/submods/container/image_digest",
				digest.clone()
			)),
			claim(Claim::ImageDigest)
		);
	}
}

#[test]
fn exactly_one_nonce_of_each_binding_is_required() {
	let tls = tls_nonce(&[0; 32]);
	assert_eq!(
		edited(|claims| claims["eat_nonce"] = json!([KEYS_NONCE])),
		claim(Claim::Nonce)
	);
	assert_eq!(
		edited(|claims| claims["eat_nonce"] = json!([tls])),
		claim(Claim::Nonce)
	);
	assert_eq!(
		edited(|claims| claims["eat_nonce"] =
			json!([tls, tls_nonce(&[1; 32]), KEYS_NONCE])),
		claim(Claim::Nonce)
	);
	assert_eq!(
		edited(|claims| remove(claims, "", "eat_nonce")),
		claim(Claim::Nonce)
	);
	assert!(edited(|claims| claims["eat_nonce"] =
		json!([KEYS_NONCE, "ekm-v1:abcdefgh", tls]))
	.is_ok());
}

#[test]
fn a_single_string_eat_nonce_cannot_carry_both_bindings() {
	assert_eq!(
		edited(|claims| claims["eat_nonce"] = json!(tls_nonce(&[0; 32]))),
		claim(Claim::Nonce)
	);
}

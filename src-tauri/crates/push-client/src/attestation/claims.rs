use serde_json::Value;

use super::{Expectations, KEYS_NONCE_PREFIX, TLS_NONCE_PREFIX};
use crate::allow_list::is_image_digest;
use crate::error::Claim;

const ISSUER: &str = "https://confidentialcomputing.googleapis.com";
const LEEWAY_SECONDS: i64 = 5 * 60;
const MAX_AGE_SECONDS: i64 = 2 * 60 * 60;
const SOFTWARE_NAME: &str = "CONFIDENTIAL_SPACE";
const DEBUG_DISABLED: &str = "disabled-since-boot";
const HARDWARE_MODEL: &str = "GCP_AMD_SEV";
const SUPPORT_ATTRIBUTE: &str = "STABLE";
const RESTART_POLICY: &str = "Always";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Attested {
	pub image_digest: String,
	pub tls_nonce: String,
	pub keys_nonce: String,
}

fn require(holds: bool, claim: Claim) -> Result<(), Claim> {
	if holds {
		Ok(())
	} else {
		Err(claim)
	}
}

fn text<'a>(claims: &'a Value, pointer: &str) -> Option<&'a str> {
	claims.pointer(pointer)?.as_str()
}

pub(super) fn check(
	claims: &Value,
	expectations: &Expectations<'_>,
) -> Result<Attested, Claim> {
	let now = expectations.now;
	require(text(claims, "/iss") == Some(ISSUER), Claim::Issuer)?;
	require(
		audience_matches(claims.get("aud"), expectations.audience),
		Claim::Audience,
	)?;
	let time = |name: &str, claim: Claim| {
		claims.get(name).and_then(Value::as_i64).ok_or(claim)
	};
	let expires = time("exp", Claim::Expired)?;
	require(
		now <= expires.saturating_add(LEEWAY_SECONDS),
		Claim::Expired,
	)?;
	let not_before = time("nbf", Claim::NotYetValid)?;
	require(
		not_before <= now.saturating_add(LEEWAY_SECONDS),
		Claim::NotYetValid,
	)?;
	let issued = time("iat", Claim::IssuedAt)?;
	require(
		issued <= now.saturating_add(LEEWAY_SECONDS)
			&& now.saturating_sub(issued) <= MAX_AGE_SECONDS,
		Claim::IssuedAt,
	)?;

	require(
		text(claims, "/swname") == Some(SOFTWARE_NAME),
		Claim::SoftwareName,
	)?;
	require(
		text(claims, "/dbgstat") == Some(DEBUG_DISABLED),
		Claim::DebugStatus,
	)?;
	require(
		text(claims, "/hwmodel") == Some(HARDWARE_MODEL),
		Claim::HardwareModel,
	)?;
	require(
		claims.get("secboot") == Some(&Value::Bool(true)),
		Claim::SecureBoot,
	)?;
	require(
		claims
			.pointer("/submods/confidential_space/support_attributes")
			.and_then(Value::as_array)
			.is_some_and(|attributes| {
				attributes
					.iter()
					.any(|attribute| attribute == SUPPORT_ATTRIBUTE)
			}),
		Claim::SupportAttributes,
	)?;
	require(
		claims.pointer("/submods/confidential_space/monitoring_enabled/memory")
			== Some(&Value::Bool(false)),
		Claim::MemoryMonitoring,
	)?;
	require(
		text(claims, "/submods/container/restart_policy")
			== Some(RESTART_POLICY),
		Claim::RestartPolicy,
	)?;
	require(
		text(claims, "/submods/gce/project_id")
			== Some(expectations.project_id),
		Claim::ProjectId,
	)?;
	let image_digest = text(claims, "/submods/container/image_digest")
		.filter(|digest| is_image_digest(digest))
		.ok_or(Claim::ImageDigest)?;
	let nonces = claims
		.get("eat_nonce")
		.and_then(Value::as_array)
		.ok_or(Claim::Nonce)?;
	Ok(Attested {
		image_digest: image_digest.to_owned(),
		tls_nonce: single_nonce(nonces, TLS_NONCE_PREFIX)?,
		keys_nonce: single_nonce(nonces, KEYS_NONCE_PREFIX)?,
	})
}

fn audience_matches(audience: Option<&Value>, expected: &str) -> bool {
	match audience {
		Some(Value::String(single)) => single == expected,
		Some(Value::Array(many)) => many.iter().any(|entry| entry == expected),
		_ => false,
	}
}

fn single_nonce(nonces: &[Value], prefix: &str) -> Result<String, Claim> {
	let mut matching = nonces
		.iter()
		.filter_map(Value::as_str)
		.filter(|nonce| nonce.starts_with(prefix));
	match (matching.next(), matching.next()) {
		(Some(nonce), None) => Ok(nonce.to_owned()),
		_ => Err(Claim::Nonce),
	}
}

use serde_json::Value;

use super::{single_nonce, text, Gated, KEYS_NONCE_PREFIX};
use crate::config::is_image_digest;
use crate::error::Claim;

const ISSUER: &str = "https://confidentialcomputing.googleapis.com";
const SOFTWARE_NAME: &str = "CONFIDENTIAL_SPACE";
const DEBUG_DISABLED: &str = "disabled-since-boot";
const HARDWARE_MODEL: &str = "GCP_AMD_SEV";
const SUPPORT_ATTRIBUTE: &str = "STABLE";
const RESTART_POLICY: &str = "Always";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Attested {
	pub image_digest: String,
	pub keys_nonce: String,
}

impl Gated {
	pub(crate) fn attested(&self) -> Result<Attested, Claim> {
		let claims = &self.claims;
		require(text(claims, "/iss") == Some(ISSUER), Claim::Issuer)?;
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
			claims.pointer(
				"/submods/confidential_space/monitoring_enabled/memory",
			) == Some(&Value::Bool(false)),
			Claim::MemoryMonitoring,
		)?;
		require(
			text(claims, "/submods/container/restart_policy")
				== Some(RESTART_POLICY),
			Claim::RestartPolicy,
		)?;
		require(
			is_absent_or_empty(
				claims.pointer("/submods/container/env_override"),
			),
			Claim::EnvOverride,
		)?;
		require(
			is_absent_or_empty(
				claims.pointer("/submods/container/cmd_override"),
			),
			Claim::CmdOverride,
		)?;
		let image_digest = text(claims, "/submods/container/image_digest")
			.filter(|digest| is_image_digest(digest))
			.ok_or(Claim::ImageDigest)?;
		let keys_nonce =
			single_nonce(claims, KEYS_NONCE_PREFIX).ok_or(Claim::Nonce)?;
		Ok(Attested {
			image_digest: image_digest.to_owned(),
			keys_nonce: keys_nonce.to_owned(),
		})
	}
}

fn is_absent_or_empty(value: Option<&Value>) -> bool {
	match value {
		None | Some(Value::Null) => true,
		Some(Value::Object(entries)) => entries.is_empty(),
		Some(Value::Array(entries)) => entries.is_empty(),
		Some(_) => false,
	}
}

fn require(holds: bool, claim: Claim) -> Result<(), Claim> {
	if holds {
		Ok(())
	} else {
		Err(claim)
	}
}

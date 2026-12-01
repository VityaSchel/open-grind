use serde_json::Value;

use super::{chain, jwt, text, Gated, TLS_NONCE_PREFIX};
use crate::error::GateFailure;

const ALGORITHM: &str = "RS256";
const LEEWAY_SECONDS: i64 = 5 * 60;
const MAX_AGE_SECONDS: i64 = 2 * 60 * 60;

pub(crate) struct Gate<'a> {
	pub root_sha256: &'a [u8; 32],
	pub audience: &'a str,
	pub project_id: &'a str,
	pub tls_nonce: &'a str,
	pub tokens_from: i64,
	pub now: i64,
}

impl Gate<'_> {
	pub(crate) fn admit(&self, token: &[u8]) -> Result<Gated, GateFailure> {
		let token =
			std::str::from_utf8(token).map_err(|_| GateFailure::Malformed)?;
		let jwt = jwt::parse(token.trim()).ok_or(GateFailure::Malformed)?;
		require(
			jwt.header.get("alg").and_then(Value::as_str) == Some(ALGORITHM),
			GateFailure::Algorithm,
		)?;
		let key =
			chain::leaf_key(jwt.header.get("x5c"), self.root_sha256, self.now)?;
		require(
			chain::signature_matches(&key, jwt.signed, &jwt.signature),
			GateFailure::Signature,
		)?;
		self.check_times(&jwt.claims)?;
		require(
			audience_matches(jwt.claims.get("aud"), self.audience),
			GateFailure::Audience,
		)?;
		require(
			text(&jwt.claims, "/submods/gce/project_id")
				== Some(self.project_id),
			GateFailure::ProjectId,
		)?;
		require(
			tls_nonce(&jwt.claims) == Some(self.tls_nonce),
			GateFailure::TlsBinding,
		)?;
		Ok(Gated { claims: jwt.claims })
	}

	fn check_times(&self, claims: &Value) -> Result<(), GateFailure> {
		let time = |name: &str, failure: GateFailure| {
			claims.get(name).and_then(Value::as_i64).ok_or(failure)
		};
		let soonest = self.now.saturating_sub(LEEWAY_SECONDS);
		let latest = self.now.saturating_add(LEEWAY_SECONDS);
		require(
			time("exp", GateFailure::Expired)? >= soonest,
			GateFailure::Expired,
		)?;
		require(
			time("nbf", GateFailure::NotYetValid)? <= latest,
			GateFailure::NotYetValid,
		)?;
		let issued = time("iat", GateFailure::IssuedAt)?;
		require(
			issued <= latest
				&& self.now.saturating_sub(issued) <= MAX_AGE_SECONDS,
			GateFailure::IssuedAt,
		)?;
		require(
			self.now >= self.tokens_from && issued >= self.tokens_from,
			GateFailure::BeforeFloor,
		)
	}
}

fn require(holds: bool, failure: GateFailure) -> Result<(), GateFailure> {
	if holds {
		Ok(())
	} else {
		Err(failure)
	}
}

fn audience_matches(audience: Option<&Value>, expected: &str) -> bool {
	match audience {
		Some(Value::String(single)) => single == expected,
		Some(Value::Array(many)) => many.iter().any(|entry| entry == expected),
		_ => false,
	}
}

fn tls_nonce(claims: &Value) -> Option<&str> {
	super::single_nonce(claims, TLS_NONCE_PREFIX)
}

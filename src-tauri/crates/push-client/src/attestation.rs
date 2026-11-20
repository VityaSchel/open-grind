use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde_json::Value;

use crate::error::{PushError, Transient, VerificationFailure};
use crate::keys::ServerKeys;

mod chain;
mod claims;
mod jwt;

pub(crate) use claims::Attested;

const TLS_NONCE_PREFIX: &str = "push-tls-v1:";
const KEYS_NONCE_PREFIX: &str = "push-keys-v1:";
const ALGORITHM: &str = "RS256";

pub(crate) struct Expectations<'a> {
	pub root_sha256: &'a [u8; 32],
	pub audience: &'a str,
	pub project_id: &'a str,
	pub now: i64,
}

pub(crate) fn verify(
	token: &str,
	expectations: &Expectations<'_>,
) -> Result<Attested, PushError> {
	let jwt = jwt::parse(token.trim()).ok_or(Transient::MalformedResponse)?;
	if jwt.header.get("alg").and_then(Value::as_str) != Some(ALGORITHM) {
		return Err(VerificationFailure::Algorithm.into());
	}
	let key = chain::leaf_key(
		jwt.header.get("x5c"),
		expectations.root_sha256,
		expectations.now,
	)?;
	if !chain::signature_matches(&key, jwt.signed, &jwt.signature) {
		return Err(VerificationFailure::Signature.into());
	}
	Ok(claims::check(&jwt.claims, expectations)?)
}

pub(crate) fn tls_nonce(spki_sha256: &[u8; 32]) -> String {
	format!("{TLS_NONCE_PREFIX}{}", URL_SAFE_NO_PAD.encode(spki_sha256))
}

pub(crate) fn keys_nonce(keys: &ServerKeys) -> String {
	format!(
		"{KEYS_NONCE_PREFIX}{}",
		URL_SAFE_NO_PAD.encode(keys.digest())
	)
}

#[cfg(test)]
mod tests;

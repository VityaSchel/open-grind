use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde_json::Value;

use crate::keys::ServerKeys;

mod chain;
mod claims;
mod gate;
mod jwt;

pub(crate) use gate::Gate;

const TLS_NONCE_PREFIX: &str = "push-tls-v1:";
const KEYS_NONCE_PREFIX: &str = "push-keys-v1:";

pub(crate) struct Gated {
	claims: Value,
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

fn text<'a>(claims: &'a Value, pointer: &str) -> Option<&'a str> {
	claims.pointer(pointer)?.as_str()
}

fn single_nonce<'a>(claims: &'a Value, prefix: &str) -> Option<&'a str> {
	let listed = match claims.get("eat_nonce")? {
		Value::Array(many) => many.as_slice(),
		one => std::slice::from_ref(one),
	};
	let mut matching = listed
		.iter()
		.filter_map(Value::as_str)
		.filter(|nonce| nonce.starts_with(prefix));
	match (matching.next(), matching.next()) {
		(Some(nonce), None) => Some(nonce),
		_ => None,
	}
}

#[cfg(test)]
mod tests;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde_json::{Map, Value};

pub(super) struct Jwt<'a> {
	pub header: Map<String, Value>,
	pub claims: Value,
	pub signed: &'a str,
	pub signature: Vec<u8>,
}

pub(super) fn parse(token: &str) -> Option<Jwt<'_>> {
	let (signed, signature) = token.rsplit_once('.')?;
	let (header, claims) = signed.split_once('.')?;
	if claims.contains('.') {
		return None;
	}
	Some(Jwt {
		header: object(header)?,
		claims: Value::Object(object(claims)?),
		signed,
		signature: URL_SAFE_NO_PAD.decode(signature).ok()?,
	})
}

fn object(part: &str) -> Option<Map<String, Value>> {
	match serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).ok()?).ok()? {
		Value::Object(map) => Some(map),
		_ => None,
	}
}

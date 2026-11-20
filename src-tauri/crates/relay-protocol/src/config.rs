use std::fmt::Write;

use boring2::sha::Sha256;

use crate::hex;

const FIRST_UNESCAPED: u32 = 0x20;
const DIGEST_SEPARATOR: &[u8] = &[0x00];

pub fn config_json(
	endpoint: &str,
	p256dh: &str,
	auth: &str,
	vapid: Option<&str>,
) -> String {
	let keys = json_object(&[
		("p256dh", json_string(p256dh)),
		("auth", json_string(auth)),
	]);
	let mut members = vec![("endpoint", json_string(endpoint)), ("keys", keys)];
	if let Some(vapid) = vapid {
		members.push(("vapid", json_string(vapid)));
	}
	json_object(&members)
}

pub fn endpoint_digest(url: &str, p256dh: &str, auth: &str) -> String {
	let mut digest = Sha256::new();
	digest.update(url.as_bytes());
	digest.update(DIGEST_SEPARATOR);
	digest.update(p256dh.as_bytes());
	digest.update(DIGEST_SEPARATOR);
	digest.update(auth.as_bytes());
	hex::encode(&digest.finish())
}

fn json_string(value: &str) -> String {
	let mut out = String::with_capacity(value.len() + 2);
	out.push('"');
	for character in value.chars() {
		match character {
			'"' | '\\' => {
				out.push('\\');
				out.push(character);
			}
			_ if u32::from(character) < FIRST_UNESCAPED => {
				let _ = write!(out, "\\u{:04x}", u32::from(character));
			}
			_ => out.push(character),
		}
	}
	out.push('"');
	out
}

fn json_object(members: &[(&str, String)]) -> String {
	let mut out = String::from("{");
	for (index, (name, value)) in members.iter().enumerate() {
		if index > 0 {
			out.push(',');
		}
		out.push_str(&json_string(name));
		out.push(':');
		out.push_str(value);
	}
	out.push('}');
	out
}

#[cfg(test)]
mod tests;

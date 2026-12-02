use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use relay_protocol::RelayKey;
use serde_json::{Map, Value};

use crate::error::LinkError;

const OFFICIAL: &str = "official";
const HTTPS_PREFIX: &str = "https://";
const MAXIMUM_PORT_DIGITS: usize = 5;
const PATH_PUNCTUATION: &[u8] = b"-._~!$&'()*+,;=:@/";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelperServer {
	Official,
	Custom(CustomServer),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomServer {
	url: String,
	relay_key: RelayKey,
	vapid_key: RelayKey,
}

impl CustomServer {
	pub fn new(
		url: &str,
		relay_key: RelayKey,
		vapid_key: &[u8],
	) -> Result<CustomServer, LinkError> {
		if !is_server_url(url) {
			return Err(LinkError::ServerUrl);
		}
		let vapid_key =
			RelayKey::from_bytes(vapid_key).ok_or(LinkError::VapidKey)?;
		Ok(CustomServer {
			url: url.to_owned(),
			relay_key,
			vapid_key,
		})
	}

	pub fn url(&self) -> &str {
		&self.url
	}

	pub fn relay_key(&self) -> &RelayKey {
		&self.relay_key
	}

	pub fn vapid_key(&self) -> &[u8; 65] {
		self.vapid_key.bytes()
	}
}

impl HelperServer {
	pub(crate) fn wire(&self) -> Value {
		match self {
			HelperServer::Official => Value::String(OFFICIAL.to_owned()),
			HelperServer::Custom(custom) => {
				let mut members = Map::new();
				members.insert(
					"url".to_owned(),
					Value::String(custom.url.clone()),
				);
				members.insert(
					"relayKey".to_owned(),
					Value::String(custom.relay_key.hex()),
				);
				members.insert(
					"vapidKey".to_owned(),
					Value::String(URL_SAFE_NO_PAD.encode(custom.vapid_key())),
				);
				Value::Object(members)
			}
		}
	}
}

fn is_server_url(url: &str) -> bool {
	let Some(rest) = url.strip_prefix(HTTPS_PREFIX) else {
		return false;
	};
	let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
	let (host, port) = match authority.split_once(':') {
		Some((host, port)) => (host, Some(port)),
		None => (authority, None),
	};
	is_host(host) && port.is_none_or(is_port) && is_path(path)
}

fn is_host(host: &str) -> bool {
	!host.is_empty()
		&& host.bytes().all(|byte| {
			byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-'
		})
}

fn is_port(port: &str) -> bool {
	(1..=MAXIMUM_PORT_DIGITS).contains(&port.len())
		&& port.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_path(path: &str) -> bool {
	path.bytes().all(|byte| {
		byte.is_ascii_alphanumeric() || PATH_PUNCTUATION.contains(&byte)
	})
}

#[cfg(test)]
mod tests;

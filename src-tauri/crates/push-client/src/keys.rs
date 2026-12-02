use std::fmt;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use boring2::sha::Sha256;
use relay_protocol::RelayKey;
use serde::Deserialize;

const POINT_SIZE: usize = 65;

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct VapidKey {
	uncompressed: [u8; POINT_SIZE],
}

impl VapidKey {
	pub fn from_base64url(text: &str) -> Option<VapidKey> {
		let bytes = URL_SAFE_NO_PAD.decode(text).ok()?;
		RelayKey::from_bytes(&bytes)?;
		Some(VapidKey {
			uncompressed: bytes.try_into().ok()?,
		})
	}

	pub fn bytes(&self) -> &[u8; POINT_SIZE] {
		&self.uncompressed
	}

	pub fn base64url(&self) -> String {
		URL_SAFE_NO_PAD.encode(self.uncompressed)
	}
}

impl fmt::Debug for VapidKey {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter
			.debug_tuple("VapidKey")
			.field(&self.base64url())
			.finish()
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerKeys {
	pub relay_key: RelayKey,
	pub vapid_key: VapidKey,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeysBody {
	relay_key: String,
	vapid_key: String,
}

impl ServerKeys {
	pub(crate) fn parse(body: &[u8]) -> Option<ServerKeys> {
		let KeysBody {
			relay_key,
			vapid_key,
		} = serde_json::from_slice(body).ok()?;
		Some(ServerKeys {
			relay_key: RelayKey::from_hex(&relay_key)?,
			vapid_key: VapidKey::from_base64url(&vapid_key)?,
		})
	}

	pub(crate) fn digest(&self) -> [u8; 32] {
		let mut hasher = Sha256::new();
		hasher.update(self.relay_key.bytes());
		hasher.update(self.vapid_key.bytes());
		hasher.finish()
	}
}

#[cfg(test)]
mod tests;

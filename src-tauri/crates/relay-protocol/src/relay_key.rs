use std::fmt;

use crate::hex;
use crate::p256::{self, POINT_SIZE};

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct RelayKey {
	uncompressed: [u8; POINT_SIZE],
}

impl RelayKey {
	pub fn from_hex(hex: &str) -> Option<RelayKey> {
		if hex.len() != POINT_SIZE * 2 {
			return None;
		}
		RelayKey::from_bytes(&hex::decode(hex)?)
	}

	pub fn from_bytes(bytes: &[u8]) -> Option<RelayKey> {
		p256::public_key(bytes)?;
		Some(RelayKey {
			uncompressed: bytes.try_into().ok()?,
		})
	}

	pub fn bytes(&self) -> &[u8; POINT_SIZE] {
		&self.uncompressed
	}

	pub fn hex(&self) -> String {
		hex::encode(&self.uncompressed)
	}
}

impl fmt::Debug for RelayKey {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter
			.debug_tuple("RelayKey")
			.field(&self.hex())
			.finish()
	}
}

#[cfg(test)]
mod tests;

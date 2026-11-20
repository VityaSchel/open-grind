use std::fmt;

use boring2::sha::Sha256;

use crate::hex;
use crate::p256::{self, POINT_SIZE};

const CODE_DOMAIN: &[u8] = b"fcm-relay verification v1";
const CODE_MODULUS: u64 = 1_000_000;
const CODE_DIGITS: usize = 6;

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

	pub fn verification_code(&self) -> String {
		let code = self.code();
		format!("{:03}-{:03}", code / 1000, code % 1000)
	}

	pub fn matches_code(&self, digits: &str) -> bool {
		digits.len() == CODE_DIGITS
			&& digits.bytes().all(|digit| digit.is_ascii_digit())
			&& digits.parse::<u64>().ok() == Some(self.code())
	}

	fn code(&self) -> u64 {
		let mut digest = Sha256::new();
		digest.update(CODE_DOMAIN);
		digest.update(&self.uncompressed);
		let digest = digest.finish();
		let mut leading = [0u8; 8];
		leading.copy_from_slice(&digest[..8]);
		u64::from_be_bytes(leading) % CODE_MODULUS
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

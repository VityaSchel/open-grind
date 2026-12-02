use std::fmt;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use zeroize::Zeroizing;

use crate::error::LinkError;

pub const PAIRING_KEY_SIZE: usize = 32;
const ACCOUNT_TAG_BYTES: usize = 16;
const ACCOUNT_TAG_LENGTH: usize = 22;

#[derive(Clone, PartialEq, Eq)]
pub struct PairingKey(Zeroizing<[u8; PAIRING_KEY_SIZE]>);

impl PairingKey {
	pub fn generate() -> Result<PairingKey, LinkError> {
		let mut bytes = Zeroizing::new([0u8; PAIRING_KEY_SIZE]);
		fill_random(&mut *bytes)?;
		Ok(PairingKey(bytes))
	}

	pub fn from_bytes(bytes: &[u8]) -> Option<PairingKey> {
		Some(PairingKey(Zeroizing::new(bytes.try_into().ok()?)))
	}

	pub fn as_bytes(&self) -> &[u8; PAIRING_KEY_SIZE] {
		&self.0
	}

	pub(crate) fn base64url(&self) -> String {
		URL_SAFE_NO_PAD.encode(*self.0)
	}
}

impl fmt::Debug for PairingKey {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str("PairingKey(..)")
	}
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AccountTag(String);

impl AccountTag {
	pub fn generate() -> Result<AccountTag, LinkError> {
		let mut bytes = [0u8; ACCOUNT_TAG_BYTES];
		fill_random(&mut bytes)?;
		Ok(AccountTag(URL_SAFE_NO_PAD.encode(bytes)))
	}

	pub fn parse(text: &str) -> Option<AccountTag> {
		(text.len() == ACCOUNT_TAG_LENGTH
			&& decode_base64url(text)?.len() == ACCOUNT_TAG_BYTES)
			.then(|| AccountTag(text.to_owned()))
	}

	pub fn as_str(&self) -> &str {
		&self.0
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SetupId(u64);

impl SetupId {
	pub fn generate() -> Result<SetupId, LinkError> {
		let mut bytes = [0u8; 8];
		fill_random(&mut bytes)?;
		Ok(SetupId(u64::from_be_bytes(bytes)))
	}

	pub fn wire(self) -> String {
		format!("{:016x}", self.0)
	}

	pub fn of_wire(wire: &str) -> Option<SetupId> {
		let valid = wire.len() == 16
			&& wire
				.bytes()
				.all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
		valid
			.then(|| u64::from_str_radix(wire, 16).ok())
			.flatten()
			.map(SetupId)
	}
}

pub(crate) fn fill_random(bytes: &mut [u8]) -> Result<(), LinkError> {
	getrandom::fill(bytes).map_err(|_| LinkError::Random)
}

pub(crate) fn decode_base64url(text: &str) -> Option<Vec<u8>> {
	let bytes = URL_SAFE_NO_PAD.decode(text).ok()?;
	(URL_SAFE_NO_PAD.encode(&bytes) == text).then_some(bytes)
}

pub(crate) fn decode_base64url_of_size(
	text: &str,
	size: usize,
) -> Option<Vec<u8>> {
	decode_base64url(text).filter(|bytes| bytes.len() == size)
}

#[cfg(test)]
mod tests;

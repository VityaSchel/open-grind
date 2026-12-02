use boring2::bn::BigNum;
use boring2::ecdsa::EcdsaSig;
use boring2::sha::Sha256;

use crate::hex;
use crate::message::RelayMessage;
use crate::p256::{self, FIELD_SIZE};
use crate::relay_key::RelayKey;

const RAW_SIGNATURE_SIZE: usize = 2 * FIELD_SIZE;
const MAX_PLAINTEXT_SIZE: usize = 2816;
const SIGNING_DOMAIN: &[u8] = b"open-grind envelope v1\0";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedEnvelope {
	json: Vec<u8>,
	signature: [u8; RAW_SIGNATURE_SIZE],
}

impl SignedEnvelope {
	pub fn split(plaintext: &[u8]) -> Option<SignedEnvelope> {
		if plaintext.len() <= RAW_SIGNATURE_SIZE
			|| plaintext.len() > MAX_PLAINTEXT_SIZE
		{
			return None;
		}
		let (json, signature) =
			plaintext.split_at(plaintext.len() - RAW_SIGNATURE_SIZE);
		Some(SignedEnvelope {
			json: json.to_vec(),
			signature: signature.try_into().ok()?,
		})
	}

	pub fn signature_hex(&self) -> String {
		hex::encode(&self.signature)
	}

	pub fn verify(&self, key: &RelayKey) -> bool {
		let Some(public_key) = p256::public_key(key.bytes()) else {
			return false;
		};
		let (r, s) = self.signature.split_at(FIELD_SIZE);
		let (Ok(r), Ok(s)) = (BigNum::from_slice(r), BigNum::from_slice(s))
		else {
			return false;
		};
		let Ok(signature) = EcdsaSig::from_private_components(r, s) else {
			return false;
		};
		let mut digest = Sha256::new();
		digest.update(SIGNING_DOMAIN);
		digest.update(&self.json);
		signature
			.verify(&digest.finish(), &public_key)
			.unwrap_or(false)
	}

	pub fn message(&self) -> Option<RelayMessage> {
		RelayMessage::parse(&self.json)
	}
}

#[cfg(test)]
mod tests;

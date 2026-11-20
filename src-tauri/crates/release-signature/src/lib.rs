use std::fmt;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use blake2::{Blake2b512, Digest};
use ed25519_dalek::{Signature, VerifyingKey};

const KEY_ALGORITHM: &[u8; 2] = b"Ed";
const LEGACY: &[u8; 2] = b"Ed";
const PREHASHED: &[u8; 2] = b"ED";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublicKey(VerifyingKey);

impl PublicKey {
	pub fn from_published(published: &str) -> Option<PublicKey> {
		let bytes: [u8; 42] =
			STANDARD.decode(published.trim()).ok()?.try_into().ok()?;
		if &bytes[..2] != KEY_ALGORITHM {
			return None;
		}
		let point: [u8; 32] = bytes[10..].try_into().ok()?;
		VerifyingKey::from_bytes(&point).ok().map(PublicKey)
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
	MissingSignature,
	SignatureEncoding,
	SignatureLength,
	NotPrehashed,
	NotLegacy,
	MissingTrustedComment,
	MissingGlobalSignature,
	PayloadMismatch,
	TrustedCommentMismatch,
	UnnamedFile,
	DifferentFile,
}

impl fmt::Display for Rejection {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(match self {
			Rejection::MissingSignature => "signature has no signature line",
			Rejection::SignatureEncoding => {
				"signature line is not valid base64"
			}
			Rejection::SignatureLength => "signature line has the wrong length",
			Rejection::NotPrehashed => {
				"signature is not a prehashed Ed25519 signature"
			}
			Rejection::NotLegacy => {
				"signature is not a legacy Ed25519 signature"
			}
			Rejection::MissingTrustedComment => {
				"signature has no trusted comment"
			}
			Rejection::MissingGlobalSignature => {
				"signature has no global signature"
			}
			Rejection::PayloadMismatch => {
				"payload does not match the release signature"
			}
			Rejection::TrustedCommentMismatch => {
				"trusted comment does not match the release signature"
			}
			Rejection::UnnamedFile => {
				"signature does not name the file it signs"
			}
			Rejection::DifferentFile => {
				"signature was made for a different file"
			}
		})
	}
}

impl std::error::Error for Rejection {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Payload<'a> {
	Prehashed { digest: &'a [u8] },
	Legacy { content: &'a [u8] },
}

impl Payload<'_> {
	fn algorithm(&self) -> (&'static [u8; 2], Rejection) {
		match self {
			Payload::Prehashed { .. } => (PREHASHED, Rejection::NotPrehashed),
			Payload::Legacy { .. } => (LEGACY, Rejection::NotLegacy),
		}
	}

	fn signed_bytes(&self) -> &[u8] {
		match self {
			Payload::Prehashed { digest } => digest,
			Payload::Legacy { content } => content,
		}
	}
}

pub struct Signed<'a> {
	pub key: &'a PublicKey,
	pub signature: &'a str,
	pub payload: Payload<'a>,
	pub file: &'a str,
}

impl Signed<'_> {
	pub fn verify(&self) -> Result<(), Rejection> {
		let mut lines = self.signature.lines().skip(1);
		let line = lines.next().ok_or(Rejection::MissingSignature)?;
		let blob = STANDARD
			.decode(line.trim())
			.map_err(|_| Rejection::SignatureEncoding)?;
		let blob: [u8; 74] =
			blob.try_into().map_err(|_| Rejection::SignatureLength)?;
		let (algorithm, wrong_algorithm) = self.payload.algorithm();
		if &blob[..2] != algorithm {
			return Err(wrong_algorithm);
		}
		let trusted = lines
			.next()
			.and_then(|line| line.strip_prefix("trusted comment: "))
			.ok_or(Rejection::MissingTrustedComment)?;
		let global: [u8; 64] = lines
			.next()
			.and_then(|line| STANDARD.decode(line.trim()).ok())
			.and_then(|bytes| bytes.try_into().ok())
			.ok_or(Rejection::MissingGlobalSignature)?;

		let PublicKey(key) = self.key;
		let signature: [u8; 64] = blob[10..].try_into().expect("64 bytes");
		key.verify_strict(
			self.payload.signed_bytes(),
			&Signature::from_bytes(&signature),
		)
		.map_err(|_| Rejection::PayloadMismatch)?;

		let mut signed_comment = Vec::with_capacity(64 + trusted.len());
		signed_comment.extend_from_slice(&signature);
		signed_comment.extend_from_slice(trusted.as_bytes());
		key.verify_strict(&signed_comment, &Signature::from_bytes(&global))
			.map_err(|_| Rejection::TrustedCommentMismatch)?;

		let named = trusted
			.split('\t')
			.find_map(|field| field.trim().strip_prefix("file:"))
			.ok_or(Rejection::UnnamedFile)?;
		if named != self.file {
			return Err(Rejection::DifferentFile);
		}
		Ok(())
	}
}

#[derive(Clone, Default)]
pub struct Prehash {
	hasher: Blake2b512,
	hashed: u64,
}

impl Prehash {
	pub fn hashed(&self) -> u64 {
		self.hashed
	}

	pub fn update(&mut self, chunk: &[u8]) {
		self.hasher.update(chunk);
		self.hashed += chunk.len() as u64;
	}

	pub fn finish(&self) -> Vec<u8> {
		self.hasher.clone().finalize().to_vec()
	}
}

pub fn prehash(payload: &[u8]) -> Vec<u8> {
	let mut digest = Prehash::default();
	digest.update(payload);
	digest.finish()
}

#[cfg(test)]
mod tests;

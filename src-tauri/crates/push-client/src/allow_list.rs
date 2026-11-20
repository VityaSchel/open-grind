use std::collections::BTreeSet;

use release_signature::{Payload, PublicKey, Signed};
use serde::Deserialize;

use crate::error::{PushError, Transient, VerificationFailure};

pub(crate) const FILE_NAME: &str = "push-allowlist.json";
const DIGEST_PREFIX: &str = "sha256:";
const DIGEST_HEX_LENGTH: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AllowList {
	sequence: u64,
	digests: BTreeSet<String>,
}

#[derive(Deserialize)]
struct SignedBody {
	list: String,
	signature: String,
}

#[derive(Deserialize)]
struct ListBody {
	sequence: u64,
	digests: Vec<String>,
}

pub(crate) fn is_image_digest(digest: &str) -> bool {
	digest.strip_prefix(DIGEST_PREFIX).is_some_and(|hex| {
		hex.len() == DIGEST_HEX_LENGTH
			&& hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
	})
}

impl AllowList {
	pub(crate) fn new(sequence: u64, digests: &[&str]) -> Option<AllowList> {
		digests
			.iter()
			.all(|digest| is_image_digest(digest))
			.then(|| AllowList {
				sequence,
				digests: digests
					.iter()
					.map(|&digest| digest.to_owned())
					.collect(),
			})
	}

	pub(crate) fn allows(&self, digest: &str) -> bool {
		self.digests.contains(digest)
	}

	pub(crate) fn adopt(&mut self, fetched: AllowList) {
		if fetched.sequence > self.sequence {
			*self = fetched;
		}
	}

	pub(crate) fn verify_signed(
		body: &[u8],
		release_key: &PublicKey,
	) -> Result<AllowList, PushError> {
		let SignedBody { list, signature } = serde_json::from_slice(body)
			.map_err(|_| Transient::MalformedResponse)?;
		Signed {
			key: release_key,
			signature: &signature,
			payload: Payload::Legacy {
				content: list.as_bytes(),
			},
			file: FILE_NAME,
		}
		.verify()
		.map_err(|_| VerificationFailure::AllowListSignature)?;
		let ListBody { sequence, digests } = serde_json::from_str(&list)
			.map_err(|_| Transient::MalformedResponse)?;
		let digests: Vec<&str> = digests.iter().map(String::as_str).collect();
		Ok(AllowList::new(sequence, &digests)
			.ok_or(Transient::MalformedResponse)?)
	}
}

#[cfg(test)]
mod tests;

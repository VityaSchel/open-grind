use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use boring2::symm::{decrypt_aead, encrypt_aead, Cipher};
use zeroize::Zeroizing;

use crate::error::LinkError;
use crate::key::{fill_random, PairingKey};
use crate::link::Route;

pub(crate) const DOMAIN: &[u8] = b"open-grind pairing v1\0";
pub(crate) const NONCE_SIZE: usize = 12;
pub(crate) const TAG_SIZE: usize = 16;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Nonce {
	Random,
	#[cfg(test)]
	Fixed([u8; NONCE_SIZE]),
}

pub(crate) fn seal(
	key: &PairingKey,
	route: Route,
	json: &[u8],
	nonce: Nonce,
) -> Result<String, LinkError> {
	let nonce = match nonce {
		Nonce::Random => {
			let mut bytes = [0u8; NONCE_SIZE];
			fill_random(&mut bytes)?;
			bytes
		}
		#[cfg(test)]
		Nonce::Fixed(bytes) => bytes,
	};
	let mut tag = [0u8; TAG_SIZE];
	let ciphertext = encrypt_aead(
		Cipher::aes_256_gcm(),
		key.as_bytes(),
		Some(&nonce),
		&associated_data(route),
		json,
		&mut tag,
	)
	.map_err(|_| LinkError::Sealing)?;
	Ok(URL_SAFE_NO_PAD.encode([&nonce[..], &ciphertext, &tag].concat()))
}

pub(crate) fn open(
	key: &PairingKey,
	route: Route,
	sealed: &[u8],
) -> Option<Zeroizing<Vec<u8>>> {
	if sealed.len() < NONCE_SIZE + TAG_SIZE {
		return None;
	}
	let (nonce, rest) = sealed.split_at(NONCE_SIZE);
	let (ciphertext, tag) = rest.split_at(rest.len() - TAG_SIZE);
	decrypt_aead(
		Cipher::aes_256_gcm(),
		key.as_bytes(),
		Some(nonce),
		&associated_data(route),
		ciphertext,
		tag,
	)
	.ok()
	.map(Zeroizing::new)
}

fn associated_data(route: Route) -> Vec<u8> {
	[DOMAIN, route.host().as_bytes()].concat()
}

#[cfg(test)]
mod tests;

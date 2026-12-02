use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use boring2::symm::{decrypt_aead, Cipher};

use super::{open, seal, Nonce, NONCE_SIZE, TAG_SIZE};
use crate::key::PairingKey;
use crate::link::Route;
use crate::test_support::key;

fn sealed_bytes(route: Route, json: &[u8], nonce: Nonce) -> Vec<u8> {
	URL_SAFE_NO_PAD
		.decode(seal(&key(), route, json, nonce).unwrap())
		.unwrap()
}

#[test]
fn a_seal_opens_under_its_key_and_route() {
	let sealed = sealed_bytes(Route::Renew, br#"{"n":1}"#, Nonce::Random);
	assert_eq!(
		open(&key(), Route::Renew, &sealed).unwrap().as_slice(),
		br#"{"n":1}"#
	);
	let empty = sealed_bytes(Route::Renew, b"", Nonce::Random);
	assert_eq!(empty.len(), NONCE_SIZE + TAG_SIZE);
	assert_eq!(open(&key(), Route::Renew, &empty).unwrap().as_slice(), b"");
}

#[test]
fn the_sealed_form_is_nonce_then_ciphertext_then_tag_under_the_pairing_domain()
{
	let nonce = [0x5a; NONCE_SIZE];
	let sealed =
		sealed_bytes(Route::PushHelper, b"secret", Nonce::Fixed(nonce));
	assert_eq!(sealed.len(), NONCE_SIZE + 6 + TAG_SIZE);
	assert_eq!(&sealed[..NONCE_SIZE], &nonce);
	assert_eq!(
		decrypt_aead(
			Cipher::aes_256_gcm(),
			key().as_bytes(),
			Some(&nonce),
			b"open-grind pairing v1\0push-helper",
			&sealed[NONCE_SIZE..NONCE_SIZE + 6],
			&sealed[NONCE_SIZE + 6..],
		)
		.unwrap(),
		b"secret"
	);
}

#[test]
fn every_seal_draws_a_new_nonce() {
	let first = sealed_bytes(Route::Renew, b"same", Nonce::Random);
	let second = sealed_bytes(Route::Renew, b"same", Nonce::Random);
	assert_ne!(first[..NONCE_SIZE], second[..NONCE_SIZE]);
	assert_ne!(first, second);
}

#[test]
fn a_seal_for_another_route_key_or_with_any_changed_byte_stays_shut() {
	let sealed = sealed_bytes(Route::Forget, b"secret", Nonce::Random);
	assert!(open(&key(), Route::Template, &sealed).is_none());
	assert!(
		open(&PairingKey::generate().unwrap(), Route::Forget, &sealed)
			.is_none()
	);
	for position in 0..sealed.len() {
		let mut changed = sealed.clone();
		changed[position] ^= 0x01;
		assert!(
			open(&key(), Route::Forget, &changed).is_none(),
			"{position}"
		);
	}
	assert!(
		open(&key(), Route::Forget, &sealed[..NONCE_SIZE + TAG_SIZE - 1])
			.is_none()
	);
	assert!(open(&key(), Route::Forget, &sealed[..sealed.len() - 1]).is_none());
}

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use boring2::bn::{BigNum, BigNumContext};
use boring2::derive::Deriver;
use boring2::ec::{EcKey, EcPoint};
use boring2::ecdsa::EcdsaSig;
use boring2::pkey::{PKey, Private};
use boring2::sha::Sha256;
use boring2::symm::{encrypt_aead, Cipher};

use crate::hex;
use crate::p256;
use crate::relay_key::RelayKey;
use crate::web_push::{
	expand, hmac, public_point, UaKeys, CONTENT_KEY_INFO, KEY_INFO, NONCE_INFO,
};

pub const REFERENCE_SCALAR: &str =
	"c9afa9d845ba75166b5c215767b1d6934e50c3db36e89b127b8a622b120f6721";
pub const REFERENCE_PUBLIC: &str = concat!(
	"04",
	"60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb6",
	"7903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299",
);
pub const PADDED_ENVELOPE_SIZE: usize = 2816;
const SENDER_PRIVATE: &str = "yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw";
const SALT: &str = "DGv6ra1nlYgDCS1FRnbzlw";
const RECORD_SIZE: u32 = 4096;
const LAST_RECORD_DELIMITER: u8 = 0x02;

pub fn reference_key() -> RelayKey {
	RelayKey::from_hex(REFERENCE_PUBLIC).expect("reference key")
}

pub fn private_key(scalar: &[u8]) -> EcKey<Private> {
	let group = p256::group().expect("P-256");
	let context = BigNumContext::new().expect("context");
	let scalar = BigNum::from_slice(scalar).expect("scalar");
	let mut point = EcPoint::new(&group).expect("point");
	point
		.mul_generator(&group, &scalar, &context)
		.expect("public point");
	EcKey::from_private_components(&group, &scalar, &point)
		.expect("private key")
}

pub fn raw_signature(json: &[u8], key: &EcKey<Private>) -> [u8; 64] {
	let mut digest = Sha256::new();
	digest.update(b"open-grind envelope v1\0");
	digest.update(json);
	let signature =
		EcdsaSig::sign(&digest.finish(), key).expect("ECDSA signature");
	let mut raw = [0u8; 64];
	raw[..32].copy_from_slice(&signature.r().to_vec_padded(32).expect("r"));
	raw[32..].copy_from_slice(&signature.s().to_vec_padded(32).expect("s"));
	raw
}

pub fn signed_by(json: &[u8], scalar_hex: &str) -> Vec<u8> {
	let key = private_key(&hex::decode(scalar_hex).expect("hex scalar"));
	[json, &raw_signature(json, &key)].concat()
}

pub fn padded(envelope: &[u8]) -> Vec<u8> {
	let mut padded = envelope.to_vec();
	padded.push(LAST_RECORD_DELIMITER);
	padded.resize(PADDED_ENVELOPE_SIZE.max(envelope.len()) + 1, 0);
	padded
}

pub fn sealed_to(keys: &UaKeys, padded: &[u8]) -> Vec<u8> {
	let sender = private_key(&decoded(SENDER_PRIVATE));
	let sender_public = public_point(&sender).expect("sender point");
	let recipient = p256::public_key(keys.public_key()).expect("UA point");
	let sender = PKey::from_ec_key(sender).expect("sender key");
	let recipient = PKey::from_ec_key(recipient).expect("UA key");
	let mut deriver = Deriver::new(&sender).expect("deriver");
	deriver.set_peer(&recipient).expect("peer");
	let shared = deriver.derive_to_vec().expect("shared secret");
	let key_info = [KEY_INFO, keys.public_key(), &sender_public].concat();
	let key_prk = hmac(keys.auth_secret(), &shared).expect("key PRK");
	let ikm = expand(&*key_prk, &key_info).expect("IKM");
	let salt = decoded(SALT);
	let prk = hmac(&salt, &*ikm).expect("PRK");
	let content_key = expand(&*prk, CONTENT_KEY_INFO).expect("CEK");
	let nonce = expand(&*prk, NONCE_INFO).expect("nonce");
	let mut tag = [0u8; 16];
	let ciphertext = encrypt_aead(
		Cipher::aes_128_gcm(),
		&content_key[..16],
		Some(&nonce[..12]),
		&[],
		padded,
		&mut tag,
	)
	.expect("AES-128-GCM");
	[
		&salt[..],
		&RECORD_SIZE.to_be_bytes(),
		&[65],
		&sender_public,
		&ciphertext,
		&tag,
	]
	.concat()
}

fn decoded(value: &str) -> Vec<u8> {
	URL_SAFE_NO_PAD.decode(value).expect("base64url fixture")
}

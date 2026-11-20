use std::fmt;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use boring2::bn::{BigNum, BigNumContext};
use boring2::derive::Deriver;
use boring2::ec::{EcKey, EcPoint, PointConversionForm};
use boring2::hash::hmac_sha256;
use boring2::pkey::{PKey, Private};
use boring2::rand::rand_bytes;
use boring2::symm::{decrypt_aead, Cipher};
use zeroize::{Zeroize, Zeroizing};

use crate::p256::{self, FIELD_SIZE, POINT_SIZE};

const AUTH_SIZE: usize = 16;
const SALT_SIZE: usize = 16;
const RS_SIZE: usize = 4;
const HEADER_SIZE: usize = SALT_SIZE + RS_SIZE + 1 + POINT_SIZE;
const TAG_SIZE: usize = 16;
const KEY_SIZE: usize = 16;
const NONCE_SIZE: usize = 12;
const MIN_RECORD_SIZE: usize = TAG_SIZE + 2;
const LAST_RECORD_DELIMITER: u8 = 0x02;
const KEY_INFO: &[u8] = b"WebPush: info\0";
const CONTENT_KEY_INFO: &[u8] = b"Content-Encoding: aes128gcm\0";
const NONCE_INFO: &[u8] = b"Content-Encoding: nonce\0";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenError {
	Header,
	RecordSize,
	SenderKey,
	KeyAgreement,
	Authentication,
	Padding,
}

impl fmt::Display for OpenError {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(match self {
			OpenError::Header => "malformed aes128gcm header",
			OpenError::RecordSize => "not a single aes128gcm record",
			OpenError::SenderKey => "sender key is not a P-256 point",
			OpenError::KeyAgreement => "key agreement failed",
			OpenError::Authentication => "record failed authentication",
			OpenError::Padding => "record has no final padding delimiter",
		})
	}
}

impl std::error::Error for OpenError {}

pub struct UaKeys {
	private_key: [u8; FIELD_SIZE],
	public_key: [u8; POINT_SIZE],
	auth_secret: [u8; AUTH_SIZE],
}

pub fn generate_keys() -> Option<UaKeys> {
	let (private_key, public_key) = generate_pair()?;
	let mut auth_secret = [0u8; AUTH_SIZE];
	rand_bytes(&mut auth_secret).ok()?;
	Some(UaKeys {
		private_key: *private_key,
		public_key,
		auth_secret,
	})
}

impl UaKeys {
	pub fn from_parts(
		private_key: &[u8],
		auth_secret: &[u8],
	) -> Option<UaKeys> {
		let key = private_ec_key(private_key)?;
		Some(UaKeys {
			private_key: private_key.try_into().ok()?,
			public_key: public_point(&key)?,
			auth_secret: auth_secret.try_into().ok()?,
		})
	}

	pub fn private_key(&self) -> &[u8; FIELD_SIZE] {
		&self.private_key
	}

	pub fn public_key(&self) -> &[u8; POINT_SIZE] {
		&self.public_key
	}

	pub fn auth_secret(&self) -> &[u8; AUTH_SIZE] {
		&self.auth_secret
	}

	pub fn p256dh(&self) -> String {
		URL_SAFE_NO_PAD.encode(self.public_key)
	}

	pub fn auth(&self) -> String {
		URL_SAFE_NO_PAD.encode(self.auth_secret)
	}
}

impl Drop for UaKeys {
	fn drop(&mut self) {
		self.private_key.zeroize();
		self.auth_secret.zeroize();
	}
}

impl fmt::Debug for UaKeys {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter
			.debug_struct("UaKeys")
			.field("p256dh", &self.p256dh())
			.finish_non_exhaustive()
	}
}

pub fn open_aes128gcm(
	record: &[u8],
	keys: &UaKeys,
) -> Result<Vec<u8>, OpenError> {
	if record.len() < HEADER_SIZE {
		return Err(OpenError::Header);
	}
	let (header, ciphertext) = record.split_at(HEADER_SIZE);
	let (salt, rest) = header.split_at(SALT_SIZE);
	let (record_size, rest) = rest.split_at(RS_SIZE);
	let (key_id_size, sender_key) = rest.split_at(1);
	if usize::from(key_id_size[0]) != POINT_SIZE {
		return Err(OpenError::Header);
	}
	let record_size = u32::from_be_bytes(
		record_size.try_into().map_err(|_| OpenError::Header)?,
	);
	let record_size =
		usize::try_from(record_size).map_err(|_| OpenError::RecordSize)?;
	if record_size < MIN_RECORD_SIZE
		|| ciphertext.len() > record_size
		|| ciphertext.len() <= TAG_SIZE
	{
		return Err(OpenError::RecordSize);
	}

	let shared = shared_secret(keys, sender_key)?;
	let key_info = [KEY_INFO, &keys.public_key, sender_key].concat();
	let key_prk = hmac(&keys.auth_secret, &shared)?;
	let ikm = expand(&key_prk[..], &key_info)?;
	let prk = hmac(salt, &*ikm)?;
	let content_key = expand(&prk[..], CONTENT_KEY_INFO)?;
	let nonce = expand(&prk[..], NONCE_INFO)?;

	let (sealed, tag) = ciphertext.split_at(ciphertext.len() - TAG_SIZE);
	let mut padded = decrypt_aead(
		Cipher::aes_128_gcm(),
		&content_key[..KEY_SIZE],
		Some(&nonce[..NONCE_SIZE]),
		&[],
		sealed,
		tag,
	)
	.map_err(|_| OpenError::Authentication)?;
	let end = padded
		.iter()
		.rposition(|&byte| byte != 0)
		.ok_or(OpenError::Padding)?;
	if padded[end] != LAST_RECORD_DELIMITER {
		return Err(OpenError::Padding);
	}
	padded.truncate(end);
	Ok(padded)
}

pub struct VapidKeyPair {
	pub public_key: String,
	pub private_key: String,
}

impl VapidKeyPair {
	pub fn generate() -> Option<VapidKeyPair> {
		let (private_key, public_key) = generate_pair()?;
		Some(VapidKeyPair {
			public_key: URL_SAFE_NO_PAD.encode(public_key),
			private_key: URL_SAFE_NO_PAD.encode(*private_key),
		})
	}
}

impl fmt::Debug for VapidKeyPair {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter
			.debug_struct("VapidKeyPair")
			.field("public_key", &self.public_key)
			.finish_non_exhaustive()
	}
}

fn generate_pair() -> Option<(Zeroizing<[u8; FIELD_SIZE]>, [u8; POINT_SIZE])> {
	let group = p256::group()?;
	let key = EcKey::generate(&group).ok()?;
	let scalar = Zeroizing::new(key.private_key().to_vec_padded(32).ok()?);
	let mut private_key = Zeroizing::new([0u8; FIELD_SIZE]);
	private_key.copy_from_slice(&scalar);
	Some((private_key, public_point(&key)?))
}

fn private_ec_key(scalar: &[u8]) -> Option<EcKey<Private>> {
	if scalar.len() != FIELD_SIZE {
		return None;
	}
	let group = p256::group()?;
	let context = BigNumContext::new().ok()?;
	let scalar = BigNum::from_slice(scalar).ok()?;
	let mut point = EcPoint::new(&group).ok()?;
	point.mul_generator(&group, &scalar, &context).ok()?;
	let key = EcKey::from_private_components(&group, &scalar, &point).ok()?;
	key.check_key().ok()?;
	Some(key)
}

fn public_point(key: &EcKey<Private>) -> Option<[u8; POINT_SIZE]> {
	let mut context = BigNumContext::new().ok()?;
	key.public_key()
		.to_bytes(key.group(), PointConversionForm::UNCOMPRESSED, &mut context)
		.ok()?
		.try_into()
		.ok()
}

fn shared_secret(
	keys: &UaKeys,
	sender_key: &[u8],
) -> Result<Zeroizing<Vec<u8>>, OpenError> {
	let sender = p256::public_key(sender_key).ok_or(OpenError::SenderKey)?;
	let sender = PKey::from_ec_key(sender).map_err(|_| OpenError::SenderKey)?;
	let private_key =
		private_ec_key(&keys.private_key).ok_or(OpenError::KeyAgreement)?;
	let private_key =
		PKey::from_ec_key(private_key).map_err(|_| OpenError::KeyAgreement)?;
	let mut deriver =
		Deriver::new(&private_key).map_err(|_| OpenError::KeyAgreement)?;
	deriver
		.set_peer(&sender)
		.map_err(|_| OpenError::KeyAgreement)?;
	deriver
		.derive_to_vec()
		.map(Zeroizing::new)
		.map_err(|_| OpenError::KeyAgreement)
}

fn hmac(key: &[u8], data: &[u8]) -> Result<Zeroizing<[u8; 32]>, OpenError> {
	hmac_sha256(key, data)
		.map(Zeroizing::new)
		.map_err(|_| OpenError::KeyAgreement)
}

fn expand(prk: &[u8], info: &[u8]) -> Result<Zeroizing<[u8; 32]>, OpenError> {
	hmac(prk, &[info, &[0x01]].concat())
}

#[cfg(test)]
mod tests;

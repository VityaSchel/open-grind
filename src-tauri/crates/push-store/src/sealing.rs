use boring2::rand::rand_bytes;
use boring2::symm::{decrypt_aead, encrypt_aead, Cipher};
use zeroize::Zeroizing;

const FORMAT: u8 = 1;
const KEY_SIZE: usize = 32;
const NONCE_SIZE: usize = 12;
const TAG_SIZE: usize = 16;

pub struct SealingKey(Zeroizing<[u8; KEY_SIZE]>);

impl SealingKey {
	pub fn generate() -> Option<SealingKey> {
		let mut key = Zeroizing::new([0u8; KEY_SIZE]);
		rand_bytes(&mut *key).ok()?;
		Some(SealingKey(key))
	}

	pub fn from_bytes(bytes: &[u8]) -> Option<SealingKey> {
		Some(SealingKey(Zeroizing::new(bytes.try_into().ok()?)))
	}

	pub fn as_bytes(&self) -> &[u8] {
		&*self.0
	}

	pub fn seal(&self, account: &str, secret: &[u8]) -> Option<Vec<u8>> {
		let mut nonce = [0u8; NONCE_SIZE];
		rand_bytes(&mut nonce).ok()?;
		let mut tag = [0u8; TAG_SIZE];
		let ciphertext = encrypt_aead(
			Cipher::aes_256_gcm(),
			&*self.0,
			Some(&nonce),
			&associated_data(account),
			secret,
			&mut tag,
		)
		.ok()?;
		Some([&[FORMAT][..], &nonce, &tag, &ciphertext].concat())
	}

	pub fn open(
		&self,
		account: &str,
		sealed: &[u8],
	) -> Option<Zeroizing<Vec<u8>>> {
		let (&format, rest) = sealed.split_first()?;
		if format != FORMAT || rest.len() < NONCE_SIZE + TAG_SIZE {
			return None;
		}
		let (nonce, rest) = rest.split_at(NONCE_SIZE);
		let (tag, ciphertext) = rest.split_at(TAG_SIZE);
		decrypt_aead(
			Cipher::aes_256_gcm(),
			&*self.0,
			Some(nonce),
			&associated_data(account),
			ciphertext,
			tag,
		)
		.ok()
		.map(Zeroizing::new)
	}
}

fn associated_data(account: &str) -> Vec<u8> {
	[&[FORMAT][..], account.as_bytes()].concat()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_secret_survives_a_seal_and_open_under_its_account() {
		let key = SealingKey::generate().unwrap();
		let sealed = key.seal("auth", b"secret").unwrap();
		assert_eq!(key.open("auth", &sealed).unwrap().as_slice(), b"secret");
		assert_eq!(
			key.open("auth", &key.seal("auth", b"").unwrap())
				.unwrap()
				.as_slice(),
			b""
		);
	}

	#[test]
	fn the_sealed_form_is_format_nonce_tag_then_ciphertext_bound_to_the_account(
	) {
		let key = SealingKey::generate().unwrap();
		let sealed = key.seal("ua_key", b"secret").unwrap();
		assert_eq!(sealed[0], FORMAT);
		assert_eq!(sealed.len(), 1 + NONCE_SIZE + TAG_SIZE + 6);
		assert_eq!(
			decrypt_aead(
				Cipher::aes_256_gcm(),
				key.as_bytes(),
				Some(&sealed[1..1 + NONCE_SIZE]),
				b"\x01ua_key",
				&sealed[1 + NONCE_SIZE + TAG_SIZE..],
				&sealed[1 + NONCE_SIZE..1 + NONCE_SIZE + TAG_SIZE],
			)
			.unwrap(),
			b"secret"
		);
	}

	#[test]
	fn a_secret_moved_to_another_account_or_opened_by_another_key_stays_shut() {
		let key = SealingKey::generate().unwrap();
		let other = SealingKey::generate().unwrap();
		let sealed = key.seal("auth", b"secret").unwrap();
		assert!(key.open("ua_key", &sealed).is_none());
		assert!(other.open("auth", &sealed).is_none());
	}

	#[test]
	fn a_truncated_changed_or_unknown_format_seal_is_refused() {
		let key = SealingKey::generate().unwrap();
		let sealed = key.seal("auth", b"secret").unwrap();
		let mut changed = sealed.clone();
		*changed.last_mut().unwrap() ^= 1;
		let mut future = sealed.clone();
		future[0] = 2;
		for refused in [
			&sealed[..1 + NONCE_SIZE + TAG_SIZE - 1],
			&changed[..],
			&future[..],
			&[][..],
		] {
			assert!(key.open("auth", refused).is_none());
		}
	}

	#[test]
	fn a_key_is_exactly_32_bytes_and_every_generated_key_is_new() {
		assert!(SealingKey::from_bytes(&[7; 31]).is_none());
		assert!(SealingKey::from_bytes(&[7; 33]).is_none());
		assert_eq!(
			SealingKey::from_bytes(&[7; 32]).unwrap().as_bytes(),
			[7; 32]
		);
		assert_ne!(
			SealingKey::generate().unwrap().as_bytes(),
			SealingKey::generate().unwrap().as_bytes()
		);
	}
}

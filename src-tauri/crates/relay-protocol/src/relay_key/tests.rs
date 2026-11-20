use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use super::RelayKey;
use crate::test_support::{bytes, reference_key, small_key, REFERENCE_PUBLIC};

fn hash_of(key: &RelayKey) -> u64 {
	let mut hasher = DefaultHasher::new();
	key.hash(&mut hasher);
	hasher.finish()
}

#[test]
fn the_reference_key_shows_658_591_although_its_digest_prefix_exceeds_i64_max()
{
	assert_eq!(reference_key().verification_code(), "658-591");
}

#[test]
fn a_code_below_one_thousand_keeps_its_leading_zeros() {
	assert_eq!(small_key().verification_code(), "000-766");
}

#[test]
fn the_code_is_written_with_ascii_digits_and_one_hyphen() {
	for key in [reference_key(), small_key()] {
		let code = key.verification_code();
		assert_eq!(code.len(), 7);
		assert!(code.bytes().enumerate().all(|(index, byte)| if index == 3 {
			byte == b'-'
		} else {
			byte.is_ascii_digit()
		}));
	}
}

#[test]
fn the_typed_code_matches_only_the_six_digits_of_this_keys_code() {
	assert!(reference_key().matches_code("658591"));
	assert!(small_key().matches_code("000766"));
	assert!(!reference_key().matches_code("658592"));
	assert!(!reference_key().matches_code("000766"));
	assert!(!small_key().matches_code("658591"));
}

#[test]
fn anything_other_than_exactly_six_ascii_digits_never_matches() {
	let attempts = [
		"",
		"766",
		"00766",
		"0000766",
		"000-766",
		" 000766",
		"000766 ",
		"+00766",
		"-00766",
		"٠٠٠٧٦٦",
		"０００７６６",
	];
	for typed in attempts {
		assert!(!small_key().matches_code(typed), "{typed}");
	}
}

#[test]
fn hex_is_the_130_lowercase_characters_of_the_uncompressed_point() {
	let key = RelayKey::from_hex(&REFERENCE_PUBLIC.to_uppercase()).unwrap();
	assert_eq!(key.hex(), REFERENCE_PUBLIC);
	assert_eq!(key.hex().len(), 130);
}

#[test]
fn bytes_are_the_uncompressed_point() {
	assert_eq!(reference_key().bytes().as_slice(), bytes(REFERENCE_PUBLIC));
}

#[test]
fn a_key_built_from_bytes_does_not_change_when_the_caller_reuses_the_array() {
	let mut source = bytes(REFERENCE_PUBLIC);
	let key = RelayKey::from_bytes(&source).unwrap();
	source[1] = 0;
	assert_eq!(key.hex(), REFERENCE_PUBLIC);
}

#[test]
fn keys_of_the_same_point_are_equal() {
	assert_eq!(
		Some(reference_key()),
		RelayKey::from_bytes(&bytes(REFERENCE_PUBLIC))
	);
	assert_eq!(
		hash_of(&reference_key()),
		hash_of(&RelayKey::from_hex(REFERENCE_PUBLIC).unwrap())
	);
	assert_ne!(reference_key(), small_key());
}

#[test]
fn only_a_65_byte_uncompressed_point_on_the_curve_is_a_relay_key() {
	let point = bytes(REFERENCE_PUBLIC);
	let mut off_curve = point.clone();
	off_curve[64] = off_curve[64].wrapping_add(1);
	let mut compressed_prefix = point.clone();
	compressed_prefix[0] = 0x03;
	let mut hybrid_prefix = point.clone();
	hybrid_prefix[0] = 0x07;
	let compressed = [&[0x03], &point[1..33]].concat();
	let x_above_prime = [&[0x04][..], &[0xff; 32], &point[33..65]].concat();
	let rejected = [
		vec![],
		vec![0; 65],
		point[..64].to_vec(),
		[&point[..], &[0]].concat(),
		off_curve,
		compressed_prefix,
		hybrid_prefix,
		compressed,
		x_above_prime,
	];
	for candidate in rejected {
		assert_eq!(RelayKey::from_bytes(&candidate), None, "{candidate:02x?}");
	}
}

#[test]
fn hex_of_the_wrong_length_or_with_non_hex_characters_is_not_a_relay_key() {
	let hex = REFERENCE_PUBLIC;
	let rejected = [
		String::new(),
		hex[..128].to_owned(),
		format!("{hex}00"),
		hex[..129].to_owned(),
		format!("{}g", &hex[..129]),
		format!("0x{}", &hex[2..]),
		format!(" {}", &hex[1..]),
	];
	for candidate in rejected {
		assert_eq!(RelayKey::from_hex(&candidate), None, "{candidate}");
	}
}

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;

use super::{generate_keys, open_aes128gcm, OpenError, UaKeys};
use crate::fixtures::sealed_to;
use crate::relay_key::RelayKey;

const RFC_PLAINTEXT: &str =
	"V2hlbiBJIGdyb3cgdXAsIEkgd2FudCB0byBiZSBhIHdhdGVybWVsb24";
const RFC_UA_PRIVATE: &str = "q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94";
const RFC_UA_PUBLIC: &str = concat!(
	"BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-",
	"AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
);
const RFC_AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";
const RFC_RECORD: &str = concat!(
	"DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6",
	"e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZ",
	"wbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN",
);
const HEADER_SIZE: usize = 86;

fn decode(value: &str) -> Vec<u8> {
	URL_SAFE_NO_PAD.decode(value).unwrap()
}

fn rfc_keys() -> UaKeys {
	UaKeys::from_parts(&decode(RFC_UA_PRIVATE), &decode(RFC_AUTH)).unwrap()
}

#[test]
fn the_rfc_8291_example_opens_to_its_plaintext() {
	assert_eq!(
		open_aes128gcm(&decode(RFC_RECORD), &rfc_keys()),
		Ok(decode(RFC_PLAINTEXT))
	);
	assert_eq!(
		decode(RFC_PLAINTEXT),
		b"When I grow up, I want to be a watermelon"
	);
}

#[test]
fn the_rfc_8291_private_key_derives_its_published_public_key() {
	let keys = rfc_keys();
	assert_eq!(keys.p256dh(), RFC_UA_PUBLIC);
	assert_eq!(keys.auth(), RFC_AUTH);
}

#[test]
fn the_test_sealer_reproduces_the_rfc_8291_example_record() {
	let padded = [decode(RFC_PLAINTEXT), vec![0x02]].concat();
	assert_eq!(
		URL_SAFE_NO_PAD.encode(sealed_to(&rfc_keys(), &padded)),
		RFC_RECORD
	);
}

#[test]
fn zero_padding_after_the_final_delimiter_is_stripped() {
	let mut padded = b"padded to the envelope size".to_vec();
	padded.push(0x02);
	padded.resize(2816 + 1, 0);
	let record = sealed_to(&rfc_keys(), &padded);
	assert_eq!(
		open_aes128gcm(&record, &rfc_keys()),
		Ok(b"padded to the envelope size".to_vec())
	);
}

#[test]
fn an_empty_plaintext_with_only_its_delimiter_opens_empty() {
	let record = sealed_to(&rfc_keys(), &[0x02, 0x00, 0x00]);
	assert_eq!(open_aes128gcm(&record, &rfc_keys()), Ok(vec![]));
}

#[test]
fn a_record_that_is_not_the_last_or_has_no_delimiter_is_refused() {
	for padded in [
		&b"more follows\x01"[..],
		b"more follows\x01\x00",
		b"\x00\x00",
		b"x",
	] {
		let record = sealed_to(&rfc_keys(), padded);
		assert_eq!(
			open_aes128gcm(&record, &rfc_keys()),
			Err(OpenError::Padding),
			"{padded:02x?}"
		);
	}
}

#[test]
fn a_changed_salt_sender_key_ciphertext_or_tag_byte_fails_to_open() {
	let record = decode(RFC_RECORD);
	for index in [0, 15, 22, 85, 86, record.len() - 17, record.len() - 1] {
		let mut changed = record.clone();
		changed[index] ^= 0x01;
		assert!(
			matches!(
				open_aes128gcm(&changed, &rfc_keys()),
				Err(OpenError::Authentication | OpenError::SenderKey)
			),
			"byte {index}"
		);
	}
}

#[test]
fn a_record_for_other_keys_fails_authentication() {
	let other = generate_keys().unwrap();
	assert_eq!(
		open_aes128gcm(&decode(RFC_RECORD), &other),
		Err(OpenError::Authentication)
	);
}

#[test]
fn a_key_id_other_than_a_65_byte_point_is_refused() {
	let mut record = decode(RFC_RECORD);
	record[20] = 64;
	assert_eq!(open_aes128gcm(&record, &rfc_keys()), Err(OpenError::Header));
}

#[test]
fn a_sender_key_that_is_not_an_uncompressed_point_on_the_curve_is_refused() {
	let record = decode(RFC_RECORD);
	let mut compressed = record.clone();
	compressed[21] = 0x02;
	let mut off_curve = record.clone();
	off_curve[85] ^= 0x01;
	for changed in [compressed, off_curve] {
		assert_eq!(
			open_aes128gcm(&changed, &rfc_keys()),
			Err(OpenError::SenderKey)
		);
	}
}

#[test]
fn a_record_shorter_than_its_header_is_refused() {
	let record = decode(RFC_RECORD);
	for length in [0, 1, HEADER_SIZE - 1] {
		assert_eq!(
			open_aes128gcm(&record[..length], &rfc_keys()),
			Err(OpenError::Header),
			"{length}"
		);
	}
}

#[test]
fn a_record_split_across_several_records_or_without_room_for_a_delimiter_is_refused(
) {
	let record = decode(RFC_RECORD);
	let ciphertext_size = record.len() - HEADER_SIZE;
	let mut shorter_record_size = record.clone();
	shorter_record_size[16..20]
		.copy_from_slice(&(ciphertext_size as u32 - 1).to_be_bytes());
	let mut below_minimum = record.clone();
	below_minimum[16..20].copy_from_slice(&17u32.to_be_bytes());
	let tag_only = record[..HEADER_SIZE + 16].to_vec();
	for refused in [shorter_record_size, below_minimum, tag_only] {
		assert_eq!(
			open_aes128gcm(&refused, &rfc_keys()),
			Err(OpenError::RecordSize)
		);
	}
	let mut exact_record_size = record.clone();
	exact_record_size[16..20]
		.copy_from_slice(&(ciphertext_size as u32).to_be_bytes());
	assert_eq!(
		open_aes128gcm(&exact_record_size, &rfc_keys()),
		Ok(decode(RFC_PLAINTEXT))
	);
}

#[test]
fn generated_keys_are_an_87_character_p256dh_point_and_a_22_character_auth() {
	for _ in 0..16 {
		let keys = generate_keys().unwrap();
		assert_eq!(keys.p256dh().len(), 87);
		assert_eq!(keys.auth().len(), 22);
		assert_eq!(decode(&keys.p256dh()), keys.public_key());
		assert_eq!(decode(&keys.auth()), keys.auth_secret());
		assert!(RelayKey::from_bytes(keys.public_key()).is_some());
	}
}

#[test]
fn generated_keys_rebuild_from_their_private_key_and_auth() {
	let keys = generate_keys().unwrap();
	let rebuilt =
		UaKeys::from_parts(keys.private_key(), keys.auth_secret()).unwrap();
	assert_eq!(rebuilt.public_key(), keys.public_key());
	assert_eq!(rebuilt.auth(), keys.auth());
}

#[test]
fn generated_keys_open_a_record_sealed_to_them() {
	let keys = generate_keys().unwrap();
	let record = sealed_to(&keys, b"hello\x02");
	assert_eq!(open_aes128gcm(&record, &keys), Ok(b"hello".to_vec()));
}

#[test]
fn every_generated_key_set_is_new() {
	let first = generate_keys().unwrap();
	let second = generate_keys().unwrap();
	assert_ne!(first.private_key(), second.private_key());
	assert_ne!(first.public_key(), second.public_key());
	assert_ne!(first.auth_secret(), second.auth_secret());
}

#[test]
fn a_private_key_with_leading_zero_bytes_keeps_all_32_bytes() {
	let mut scalar = [0u8; 32];
	scalar[30] = 0x01;
	scalar[31] = 0x02;
	let keys = UaKeys::from_parts(&scalar, &[7; 16]).unwrap();
	assert_eq!(keys.private_key(), &scalar);
}

#[test]
fn a_zero_or_out_of_range_private_key_or_a_wrong_size_auth_is_refused() {
	let order = concat!(
		"ffffffff00000000ffffffffffffffff",
		"bce6faada7179e84f3b9cac2fc632551",
	);
	let order = crate::hex::decode(order).unwrap();
	let valid = decode(RFC_UA_PRIVATE);
	assert!(UaKeys::from_parts(&[0; 32], &[7; 16]).is_none());
	assert!(UaKeys::from_parts(&order, &[7; 16]).is_none());
	assert!(UaKeys::from_parts(&[0xff; 32], &[7; 16]).is_none());
	assert!(UaKeys::from_parts(&valid[..31], &[7; 16]).is_none());
	assert!(UaKeys::from_parts(&valid, &[7; 15]).is_none());
	assert!(UaKeys::from_parts(&valid, &[7; 17]).is_none());
}

#[test]
fn debug_output_shows_the_public_key_and_never_the_secrets() {
	let keys = rfc_keys();
	let shown = format!("{keys:?}");
	assert!(shown.contains(RFC_UA_PUBLIC));
	assert!(!shown.contains(RFC_UA_PRIVATE));
	assert!(!shown.contains(RFC_AUTH));
}

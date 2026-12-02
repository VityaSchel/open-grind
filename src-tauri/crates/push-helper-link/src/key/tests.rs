use super::{AccountTag, PairingKey, PAIRING_KEY_SIZE};

#[test]
fn a_generated_pairing_key_is_32_random_bytes() {
	let first = PairingKey::generate().unwrap();
	let second = PairingKey::generate().unwrap();
	assert_eq!(first.as_bytes().len(), PAIRING_KEY_SIZE);
	assert_ne!(first, second);
}

#[test]
fn a_pairing_key_is_only_built_from_exactly_32_bytes() {
	assert!(PairingKey::from_bytes(&[7; 32]).is_some());
	for size in [0, 16, 31, 33, 64] {
		assert!(PairingKey::from_bytes(&vec![7; size]).is_none(), "{size}");
	}
}

#[test]
fn a_pairing_key_never_shows_its_bytes() {
	let key = PairingKey::from_bytes(&[0xab; 32]).unwrap();
	assert_eq!(format!("{key:?}"), "PairingKey(..)");
}

#[test]
fn a_pairing_key_travels_as_unpadded_base64url() {
	let key = PairingKey::from_bytes(&[0xfb; 32]).unwrap();
	assert_eq!(
		key.base64url(),
		"-_v7-_v7-_v7-_v7-_v7-_v7-_v7-_v7-_v7-_v7-_s"
	);
}

#[test]
fn a_generated_account_tag_is_22_base64url_characters_of_16_random_bytes() {
	let first = AccountTag::generate().unwrap();
	let second = AccountTag::generate().unwrap();
	assert_eq!(first.as_str().len(), 22);
	assert_eq!(AccountTag::parse(first.as_str()), Some(first.clone()));
	assert_ne!(first, second);
}

#[test]
fn only_a_canonical_22_character_tag_is_an_account_tag() {
	assert!(AccountTag::parse("AAECAwQFBgcICQoLDA0ODw").is_some());
	for rejected in [
		"",
		"short",
		"AAECAwQFBgcICQoLDA0ODx",
		"AAECAwQFBgcICQoLDA0ODw==",
		"AAECAwQFBgcICQoLDA0OD+",
		"AAECAwQFBgcICQoLDA0OD/",
		"AAECAwQFBgcICQoLDA0ODwA",
		"AAECAwQFBgcICQoLDA0OD",
		"AAECAwQFBgcICQoLDA0OD ",
	] {
		assert_eq!(AccountTag::parse(rejected), None, "{rejected}");
	}
}

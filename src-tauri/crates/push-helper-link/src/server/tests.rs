use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde_json::json;

use super::{CustomServer, HelperServer};
use crate::error::LinkError;
use crate::test_support::{bytes, relay_key, RELAY_KEY, VAPID_KEY};

#[test]
fn the_official_server_is_named_on_the_wire() {
	assert_eq!(HelperServer::Official.wire(), json!("official"));
}

#[test]
fn a_custom_server_carries_its_url_relay_key_and_vapid_key() {
	let server = CustomServer::new(
		"https://relay.example.org",
		relay_key(),
		&bytes(VAPID_KEY),
	)
	.unwrap();
	assert_eq!(server.url(), "https://relay.example.org");
	assert_eq!(server.vapid_key().as_slice(), bytes(VAPID_KEY));
	assert_eq!(
		HelperServer::Custom(server).wire(),
		json!({
			"url": "https://relay.example.org",
			"relayKey": RELAY_KEY,
			"vapidKey": URL_SAFE_NO_PAD.encode(bytes(VAPID_KEY)),
		})
	);
}

#[test]
fn a_custom_server_url_is_https_with_a_host_and_nothing_the_helper_refuses() {
	for accepted in [
		"https://relay.example.org",
		"https://relay.example.org/",
		"https://relay.example.org:8443/fcm-relay/v2",
		"https://10.0.0.7",
	] {
		assert!(
			CustomServer::new(accepted, relay_key(), &bytes(VAPID_KEY)).is_ok(),
			"{accepted}"
		);
	}
	for rejected in [
		"",
		"http://relay.example.org",
		"HTTPS://relay.example.org",
		"https://",
		"https:///path",
		"https://user@relay.example.org",
		"https://user:secret@relay.example.org",
		"https://relay.example.org?x=1",
		"https://relay.example.org#top",
		"https://relay.example.org:",
		"https://relay.example.org:123456",
		"https://relay.example.org:80a",
		"https://relay example.org",
		"https://relay.example.org/a%20b",
		"https://relay.example.org/\\",
		"https://rélay.example.org",
		" https://relay.example.org",
	] {
		assert_eq!(
			CustomServer::new(rejected, relay_key(), &bytes(VAPID_KEY)),
			Err(LinkError::ServerUrl),
			"{rejected}"
		);
	}
}

#[test]
fn a_custom_server_needs_an_uncompressed_p256_vapid_key() {
	let point = bytes(VAPID_KEY);
	let mut off_curve = point.clone();
	off_curve[64] ^= 0x01;
	let compressed = [&[0x02], &point[1..33]].concat();
	for rejected in [vec![], point[..64].to_vec(), off_curve, compressed] {
		assert_eq!(
			CustomServer::new(
				"https://relay.example.org",
				relay_key(),
				&rejected
			),
			Err(LinkError::VapidKey)
		);
	}
}

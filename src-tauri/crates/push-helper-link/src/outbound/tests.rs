use serde_json::{json, Value};

use super::{sealed_forget, sealed_pair, sealed_renew, sealed_template};
use crate::counter::OutboundCounter;
use crate::error::LinkError;
use crate::json::canonical;
use crate::key::AccountTag;
use crate::key::PairingKey;
use crate::link::SealedLink;
use crate::seal::Nonce;
use crate::template::NotificationTemplate;

use crate::link::Route;
use crate::server::HelperServer;
use crate::test_support::{
	account, custom_server, key, opened_request, small_template, RELAY_KEY,
};

fn pair_link(
	key: &PairingKey,
	counter: i64,
	account: &AccountTag,
	server: &HelperServer,
	template: Option<&NotificationTemplate>,
) -> Result<SealedLink, LinkError> {
	sealed_pair(key, counter, account, server, template, Nonce::Random)
}

fn renew_link(
	key: &PairingKey,
	counter: i64,
	account: &AccountTag,
) -> Result<SealedLink, LinkError> {
	sealed_renew(key, counter, account, Nonce::Random)
}

fn forget_link(
	key: &PairingKey,
	counter: i64,
	accounts: &[AccountTag],
) -> Result<SealedLink, LinkError> {
	sealed_forget(key, counter, accounts, Nonce::Random)
}

fn template_link(
	key: &PairingKey,
	counter: i64,
	account: &AccountTag,
	template: &NotificationTemplate,
) -> Result<SealedLink, LinkError> {
	sealed_template(key, counter, account, template, Nonce::Random)
}

fn names(link: &crate::link::SealedLink) -> Vec<String> {
	opened_request(link, &key()).keys().cloned().collect()
}

#[test]
fn a_pair_link_carries_its_key_and_the_account_server_and_template() {
	let template = small_template();
	let link = pair_link(
		&key(),
		1,
		&account(),
		&HelperServer::Official,
		Some(&template),
	)
	.unwrap();
	assert_eq!(link.route(), Route::Pair);
	assert!(link.as_str().starts_with(&format!(
		"opengrind-notifications://pair?v=1&k={}&m=",
		key().base64url()
	)));
	let request = opened_request(&link, &key());
	assert_eq!(request["n"], json!(1));
	assert_eq!(request["account"], json!(account().as_str()));
	assert_eq!(request["server"], json!("official"));
	assert_eq!(&request["template"], template.source());
	assert_eq!(request.len(), 4);
}

#[test]
fn a_pair_link_without_a_template_leaves_the_member_out() {
	let link = pair_link(&key(), 1, &account(), &HelperServer::Official, None)
		.unwrap();
	assert_eq!(names(&link), ["account", "n", "server"]);
}

#[test]
fn the_pair_message_is_sealed_in_the_helpers_canonical_form() {
	let link = pair_link(&key(), 1, &account(), &HelperServer::Official, None)
		.unwrap();
	let read = crate::link::read_link(link.as_str()).unwrap();
	let json = crate::seal::open(&key(), Route::Pair, &read.sealed).unwrap();
	assert_eq!(
		std::str::from_utf8(&json).unwrap(),
		r#"{"account":"AAECAwQFBgcICQoLDA0ODw","n":1,"server":"official"}"#
	);
}

#[test]
fn a_pair_link_for_a_custom_server_names_its_url_and_both_keys() {
	let link = pair_link(
		&key(),
		1,
		&account(),
		&HelperServer::Custom(custom_server()),
		None,
	)
	.unwrap();
	let server = &opened_request(&link, &key())["server"];
	assert_eq!(server["url"], json!("https://relay.example.org"));
	assert_eq!(server["relayKey"], json!(RELAY_KEY));
	assert_eq!(server.as_object().unwrap().len(), 3);
}

#[test]
fn a_renew_link_carries_only_its_counter_and_account_and_never_the_key() {
	let link = renew_link(&key(), 4, &account()).unwrap();
	assert_eq!(link.route(), Route::Renew);
	assert!(link
		.as_str()
		.starts_with("opengrind-notifications://renew?v=1&m="));
	assert_eq!(names(&link), ["account", "n"]);
	assert_eq!(opened_request(&link, &key())["n"], json!(4));
}

#[test]
fn a_forget_link_names_the_accounts_to_forget() {
	let other = AccountTag::generate().unwrap();
	let link = forget_link(&key(), 3, &[account(), other.clone()]).unwrap();
	assert_eq!(link.route(), Route::Forget);
	assert!(link
		.as_str()
		.starts_with("opengrind-notifications://forget?v=1&m="));
	assert_eq!(
		opened_request(&link, &key())["accounts"],
		json!([account().as_str(), other.as_str()])
	);
	assert_eq!(forget_link(&key(), 3, &[]), Err(LinkError::NoAccounts));
}

#[test]
fn a_template_link_carries_the_account_and_the_template() {
	let template = small_template();
	let link = template_link(&key(), 5, &account(), &template).unwrap();
	assert_eq!(link.route(), Route::Template);
	assert!(link
		.as_str()
		.starts_with("opengrind-notifications://template?v=1&m="));
	let request = opened_request(&link, &key());
	assert_eq!(
		canonical(&request["template"]),
		canonical(template.source())
	);
	assert_eq!(names(&link), ["account", "n", "template"]);
}

#[test]
fn every_link_needs_a_positive_counter() {
	let template = small_template();
	for counter in [0, -1, i64::MIN] {
		assert_eq!(
			pair_link(
				&key(),
				counter,
				&account(),
				&HelperServer::Official,
				None
			),
			Err(LinkError::Counter)
		);
		assert_eq!(
			renew_link(&key(), counter, &account()),
			Err(LinkError::Counter)
		);
		assert_eq!(
			forget_link(&key(), counter, &[account()]),
			Err(LinkError::Counter)
		);
		assert_eq!(
			template_link(&key(), counter, &account(), &template),
			Err(LinkError::Counter)
		);
	}
	let link = renew_link(&key(), i64::MAX, &account()).unwrap();
	assert_eq!(opened_request(&link, &key())["n"], Value::from(i64::MAX));
}

#[test]
fn the_largest_template_still_fits_in_a_link() {
	let base = json!({"v": 1, "rev": 0, "strings": {"fallback": ""}});
	let padding =
		crate::template::MAXIMUM_TEMPLATE_SIZE - canonical(&base).len();
	let largest = crate::template::NotificationTemplate::from_value(json!({
		"v": 1, "rev": 0, "strings": {"fallback": "\u{1}".repeat(padding / 6)}
	}))
	.unwrap();
	let link = template_link(&key(), 1, &account(), &largest).unwrap();
	assert!(link.as_str().len() <= crate::link::MAXIMUM_LINK_LENGTH);
}

#[test]
fn a_public_pair_link_always_comes_with_a_new_key_and_a_counter_at_one() {
	let (first_key, first_counter, first) =
		super::pair_link(&account(), &HelperServer::Official, None).unwrap();
	let (second_key, _, _) =
		super::pair_link(&account(), &HelperServer::Official, None).unwrap();
	assert_ne!(first_key, second_key);
	assert_eq!(first_counter.last(), 1);
	assert_eq!(opened_request(&first, &first_key)["n"], json!(1));
	assert_eq!(
		crate::link::read_link(first.as_str()).unwrap().carried_key,
		Some(first_key)
	);
}

#[test]
fn every_public_link_draws_the_next_counter_value() {
	let mut counter = OutboundCounter::resume(1).unwrap();
	let template = small_template();
	let links = [
		super::renew_link(&key(), &mut counter, &account()).unwrap(),
		super::template_link(&key(), &mut counter, &account(), &template)
			.unwrap(),
		super::forget_link(&key(), &mut counter, &[account()]).unwrap(),
		super::renew_link(&key(), &mut counter, &account()).unwrap(),
	];
	let counters: Vec<i64> = links
		.iter()
		.map(|link| opened_request(link, &key())["n"].as_i64().unwrap())
		.collect();
	assert_eq!(counters, [2, 3, 4, 5]);
	assert_eq!(counter.last(), 5);
}

#[test]
fn a_public_link_refuses_a_counter_that_cannot_move_forward() {
	let mut counter = OutboundCounter::resume(i64::MAX).unwrap();
	assert_eq!(
		super::renew_link(&key(), &mut counter, &account()),
		Err(LinkError::Counter)
	);
	assert_eq!(counter.last(), i64::MAX);
}

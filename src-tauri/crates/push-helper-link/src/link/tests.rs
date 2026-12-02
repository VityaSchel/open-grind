use serde_json::{json, Map};

use super::{read_link, seal_link, Route, MAXIMUM_LINK_LENGTH};
use crate::error::LinkError;
use crate::seal::Nonce;
use crate::test_support::key;

fn sealed_value(route: Route) -> String {
	sealed_members(route, Map::new())
}

fn sealed_members(
	route: Route,
	members: Map<String, serde_json::Value>,
) -> String {
	let link = seal_link(route, &key(), members, Nonce::Random).unwrap();
	let (_, sealed) = link.as_str().rsplit_once("&m=").unwrap();
	sealed.to_owned()
}

#[test]
fn each_route_has_its_scheme_and_host() {
	for (route, scheme, host) in [
		(Route::Pair, "opengrind-notifications", "pair"),
		(Route::Forget, "opengrind-notifications", "forget"),
		(Route::Template, "opengrind-notifications", "template"),
		(Route::Renew, "opengrind-notifications", "renew"),
		(Route::PushHelper, "opengrind", "push-helper"),
	] {
		assert_eq!((route.scheme(), route.host()), (scheme, host));
	}
}

#[test]
fn a_link_is_version_then_key_on_pair_links_only_then_the_seal() {
	let pair =
		seal_link(Route::Pair, &key(), Map::new(), Nonce::Random).unwrap();
	assert!(pair.as_str().starts_with(&format!(
		"opengrind-notifications://pair?v=1&k={}&m=",
		key().base64url()
	)));
	let renew =
		seal_link(Route::Renew, &key(), Map::new(), Nonce::Random).unwrap();
	assert!(renew
		.as_str()
		.starts_with("opengrind-notifications://renew?v=1&m="));
	assert_eq!(format!("{renew:?}"), "SealedLink { route: Renew, .. }");
}

#[test]
fn a_well_formed_link_reads_back_its_route_key_and_seal() {
	let pair =
		seal_link(Route::Pair, &key(), Map::new(), Nonce::Random).unwrap();
	let read = read_link(pair.as_str()).unwrap();
	assert_eq!(read.route, Route::Pair);
	assert_eq!(read.carried_key, Some(key()));
	let sealed = sealed_value(Route::PushHelper);
	let reordered = format!("opengrind://push-helper?m={sealed}&v=1");
	let read = read_link(&reordered).unwrap();
	assert_eq!(read.route, Route::PushHelper);
	assert_eq!(read.carried_key, None);
}

#[test]
fn links_with_another_shape_are_refused_like_the_helper_refuses_them() {
	let sealed = sealed_value(Route::PushHelper);
	let key = key().base64url();
	for (link, error) in [
		(
			format!("opengrind:push-helper?v=1&m={sealed}"),
			LinkError::Scheme,
		),
		(
			format!("OPENGRIND://push-helper?v=1&m={sealed}"),
			LinkError::Scheme,
		),
		(
			format!("https://push-helper?v=1&m={sealed}"),
			LinkError::Scheme,
		),
		(
			format!("opengrind://forget?v=1&m={sealed}"),
			LinkError::Route,
		),
		(
			format!("opengrind://PUSH-HELPER?v=1&m={sealed}"),
			LinkError::Route,
		),
		(
			format!("opengrind-notifications://push-helper?v=1&m={sealed}"),
			LinkError::Route,
		),
		(format!("opengrind://?v=1&m={sealed}"), LinkError::Route),
		(
			format!("opengrind://push-helper/?v=1&m={sealed}"),
			LinkError::Path,
		),
		(
			format!("opengrind://push-helper/x?v=1&m={sealed}"),
			LinkError::Path,
		),
		(
			format!("opengrind://user@push-helper?v=1&m={sealed}"),
			LinkError::Authority,
		),
		(
			format!("opengrind://push-helper:1?v=1&m={sealed}"),
			LinkError::Authority,
		),
		(
			format!("opengrind://push-helper?v=1&m={sealed}#x"),
			LinkError::Fragment,
		),
		(
			"opengrind://push-helper".to_owned(),
			LinkError::MissingParameter,
		),
		(
			format!("opengrind://push-helper?m={sealed}"),
			LinkError::MissingParameter,
		),
		(
			"opengrind://push-helper?v=1".to_owned(),
			LinkError::MissingParameter,
		),
		(
			format!("opengrind://push-helper?v=2&m={sealed}"),
			LinkError::Version,
		),
		(
			format!("opengrind://push-helper?v=&m={sealed}"),
			LinkError::Version,
		),
		(
			format!("opengrind://push-helper?v=1&m={sealed}&m={sealed}"),
			LinkError::DuplicateParameter,
		),
		(
			format!("opengrind://push-helper?v=1&v=1&m={sealed}"),
			LinkError::DuplicateParameter,
		),
		(
			format!("opengrind://push-helper?v=1&m={sealed}&x=1"),
			LinkError::UnknownParameter,
		),
		(
			format!("opengrind://push-helper?v=1&M={sealed}"),
			LinkError::UnknownParameter,
		),
		(
			format!("opengrind://push-helper?v=1&m={sealed}&"),
			LinkError::Query,
		),
		(
			format!("opengrind://push-helper?v=1&&m={sealed}"),
			LinkError::Query,
		),
		(
			format!("opengrind://push-helper?v&m={sealed}"),
			LinkError::Query,
		),
		(
			format!("opengrind://push-helper?v=%31&m={sealed}"),
			LinkError::Query,
		),
		(
			format!("opengrind://push-helper?v=1&m={sealed}+"),
			LinkError::Query,
		),
		(
			format!("opengrind://push-helper?v=1&m={sealed}="),
			LinkError::Query,
		),
		(
			format!("opengrind://push-helper?v=1&m={sealed}?"),
			LinkError::Query,
		),
		(
			format!("opengrind://push-helper?v=1&k={key}&m={sealed}"),
			LinkError::CarriedKey,
		),
		(
			format!("opengrind-notifications://renew?v=1&k={key}&m={sealed}"),
			LinkError::CarriedKey,
		),
		(
			format!("opengrind-notifications://pair?v=1&k=AAAA&m={sealed}"),
			LinkError::CarriedKey,
		),
		(
			"opengrind://push-helper?v=1&m=".to_owned(),
			LinkError::SealEncoding,
		),
		(
			format!("opengrind://push-helper?v=1&m={}", "A".repeat(36)),
			LinkError::SealEncoding,
		),
		(
			format!("opengrind://push-helper?v=1&m={sealed}A"),
			LinkError::SealEncoding,
		),
	] {
		assert_eq!(read_link(&link), Err(error), "{link}");
	}
}

#[test]
fn a_seal_with_stray_trailing_bits_is_refused() {
	let mut members = Map::new();
	members.insert("n".to_owned(), json!(1));
	let sealed = sealed_members(Route::PushHelper, members);
	assert_eq!(sealed.len() % 4, 3);
	let alphabet =
		"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
	let last = alphabet.find(sealed.chars().last().unwrap()).unwrap();
	let altered = alphabet.chars().nth(last ^ 1).unwrap();
	let changed = format!("{}{altered}", &sealed[..sealed.len() - 1]);
	assert!(
		read_link(&format!("opengrind://push-helper?v=1&m={sealed}")).is_ok()
	);
	assert_eq!(
		read_link(&format!("opengrind://push-helper?v=1&m={changed}")),
		Err(LinkError::SealEncoding)
	);
}

#[test]
fn a_link_longer_than_128_kib_is_refused_before_anything_else() {
	let long = format!(
		"opengrind://push-helper?v=1&m={}",
		"A".repeat(MAXIMUM_LINK_LENGTH)
	);
	assert_eq!(read_link(&long), Err(LinkError::TooLong));
	let junk = "x".repeat(MAXIMUM_LINK_LENGTH + 1);
	assert_eq!(read_link(&junk), Err(LinkError::TooLong));
}

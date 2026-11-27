use serde_json::{Map, Value};

use crate::error::LinkError;
use crate::key::{AccountTag, PairingKey};
use crate::link::{seal_link, Route, SealedLink};
use crate::seal::Nonce;
use crate::server::HelperServer;
use crate::template::NotificationTemplate;

pub fn pair_link(
	key: &PairingKey,
	counter: i64,
	account: &AccountTag,
	server: &HelperServer,
	template: Option<&NotificationTemplate>,
) -> Result<SealedLink, LinkError> {
	sealed_pair(key, counter, account, server, template, Nonce::Random)
}

pub fn renew_link(
	key: &PairingKey,
	counter: i64,
	account: &AccountTag,
) -> Result<SealedLink, LinkError> {
	sealed_renew(key, counter, account, Nonce::Random)
}

pub fn forget_link(
	key: &PairingKey,
	counter: i64,
	accounts: &[AccountTag],
) -> Result<SealedLink, LinkError> {
	sealed_forget(key, counter, accounts, Nonce::Random)
}

pub fn template_link(
	key: &PairingKey,
	counter: i64,
	account: &AccountTag,
	template: &NotificationTemplate,
) -> Result<SealedLink, LinkError> {
	sealed_template(key, counter, account, template, Nonce::Random)
}

pub(crate) fn sealed_pair(
	key: &PairingKey,
	counter: i64,
	account: &AccountTag,
	server: &HelperServer,
	template: Option<&NotificationTemplate>,
	nonce: Nonce,
) -> Result<SealedLink, LinkError> {
	let mut members = numbered(counter)?;
	members.insert("account".to_owned(), tag(account));
	members.insert("server".to_owned(), server.wire());
	if let Some(template) = template {
		members.insert("template".to_owned(), template.source().clone());
	}
	seal_link(Route::Pair, key, members, nonce)
}

pub(crate) fn sealed_renew(
	key: &PairingKey,
	counter: i64,
	account: &AccountTag,
	nonce: Nonce,
) -> Result<SealedLink, LinkError> {
	let mut members = numbered(counter)?;
	members.insert("account".to_owned(), tag(account));
	seal_link(Route::Renew, key, members, nonce)
}

pub(crate) fn sealed_forget(
	key: &PairingKey,
	counter: i64,
	accounts: &[AccountTag],
	nonce: Nonce,
) -> Result<SealedLink, LinkError> {
	if accounts.is_empty() {
		return Err(LinkError::NoAccounts);
	}
	let mut members = numbered(counter)?;
	members.insert(
		"accounts".to_owned(),
		Value::Array(accounts.iter().map(tag).collect()),
	);
	seal_link(Route::Forget, key, members, nonce)
}

pub(crate) fn sealed_template(
	key: &PairingKey,
	counter: i64,
	account: &AccountTag,
	template: &NotificationTemplate,
	nonce: Nonce,
) -> Result<SealedLink, LinkError> {
	let mut members = numbered(counter)?;
	members.insert("account".to_owned(), tag(account));
	members.insert("template".to_owned(), template.source().clone());
	seal_link(Route::Template, key, members, nonce)
}

fn numbered(counter: i64) -> Result<Map<String, Value>, LinkError> {
	if counter <= 0 {
		return Err(LinkError::Counter);
	}
	let mut members = Map::new();
	members.insert("n".to_owned(), Value::from(counter));
	Ok(members)
}

fn tag(account: &AccountTag) -> Value {
	Value::String(account.as_str().to_owned())
}

#[cfg(test)]
mod tests;

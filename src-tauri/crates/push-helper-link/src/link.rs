use std::fmt;

use serde_json::{Map, Value};
use zeroize::Zeroizing;

use crate::error::LinkError;
use crate::json::canonical;
use crate::key::{decode_base64url, PairingKey};
use crate::seal::{self, Nonce, NONCE_SIZE, TAG_SIZE};

pub const HELPER_SCHEME: &str = "opengrind-notifications";
pub const APP_SCHEME: &str = "opengrind";
pub const MAXIMUM_LINK_LENGTH: usize = 128 * 1024;
const VERSION: &str = "1";
const SCHEME_SEPARATOR: &str = "://";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
	Pair,
	Forget,
	Template,
	Renew,
	PushHelper,
}

impl Route {
	const ALL: [Route; 5] = [
		Route::Pair,
		Route::Forget,
		Route::Template,
		Route::Renew,
		Route::PushHelper,
	];

	pub fn scheme(self) -> &'static str {
		match self {
			Route::Pair | Route::Forget | Route::Template | Route::Renew => {
				HELPER_SCHEME
			}
			Route::PushHelper => APP_SCHEME,
		}
	}

	pub fn host(self) -> &'static str {
		match self {
			Route::Pair => "pair",
			Route::Forget => "forget",
			Route::Template => "template",
			Route::Renew => "renew",
			Route::PushHelper => "push-helper",
		}
	}
}

#[derive(Clone, PartialEq, Eq)]
pub struct SealedLink {
	route: Route,
	url: String,
}

impl SealedLink {
	pub fn route(&self) -> Route {
		self.route
	}

	pub fn as_str(&self) -> &str {
		&self.url
	}

	pub fn into_string(self) -> String {
		self.url
	}
}

impl fmt::Debug for SealedLink {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter
			.debug_struct("SealedLink")
			.field("route", &self.route)
			.finish_non_exhaustive()
	}
}

pub(crate) fn seal_link(
	route: Route,
	key: &PairingKey,
	members: Map<String, Value>,
	nonce: Nonce,
) -> Result<SealedLink, LinkError> {
	let json = Zeroizing::new(canonical(&Value::Object(members)));
	let sealed = seal::seal(key, route, &json, nonce)?;
	let carried_key = match route {
		Route::Pair => format!("&k={}", key.base64url()),
		Route::Forget | Route::Template | Route::Renew | Route::PushHelper => {
			String::new()
		}
	};
	let url = format!(
		"{}{SCHEME_SEPARATOR}{}?v={VERSION}{carried_key}&m={sealed}",
		route.scheme(),
		route.host()
	);
	if url.len() > MAXIMUM_LINK_LENGTH {
		return Err(LinkError::TooLong);
	}
	Ok(SealedLink { route, url })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReadLink {
	pub(crate) route: Route,
	pub(crate) carried_key: Option<PairingKey>,
	pub(crate) sealed: Vec<u8>,
}

pub(crate) fn read_link(url: &str) -> Result<ReadLink, LinkError> {
	if url.len() > MAXIMUM_LINK_LENGTH {
		return Err(LinkError::TooLong);
	}
	let (scheme, rest) =
		url.split_once(SCHEME_SEPARATOR).ok_or(LinkError::Scheme)?;
	if scheme != HELPER_SCHEME && scheme != APP_SCHEME {
		return Err(LinkError::Scheme);
	}
	if rest.contains('#') {
		return Err(LinkError::Fragment);
	}
	let (location, query) = rest.split_once('?').unwrap_or((rest, ""));
	let (authority, path) =
		location.split_at(location.find('/').unwrap_or(location.len()));
	if authority.contains(['@', ':']) {
		return Err(LinkError::Authority);
	}
	if !path.is_empty() {
		return Err(LinkError::Path);
	}
	let route = Route::ALL
		.into_iter()
		.find(|route| route.scheme() == scheme && route.host() == authority)
		.ok_or(LinkError::Route)?;
	let parameters = Parameters::parse(query)?;
	if parameters.version.ok_or(LinkError::MissingParameter)? != VERSION {
		return Err(LinkError::Version);
	}
	let carried_key = match (route, parameters.key) {
		(_, None) => None,
		(Route::Pair, Some(text)) => Some(
			decode_base64url(text)
				.and_then(|bytes| PairingKey::from_bytes(&bytes))
				.ok_or(LinkError::CarriedKey)?,
		),
		(
			Route::Forget | Route::Template | Route::Renew | Route::PushHelper,
			Some(_),
		) => return Err(LinkError::CarriedKey),
	};
	let sealed =
		decode_base64url(parameters.sealed.ok_or(LinkError::MissingParameter)?)
			.filter(|sealed| sealed.len() >= NONCE_SIZE + TAG_SIZE)
			.ok_or(LinkError::SealEncoding)?;
	Ok(ReadLink {
		route,
		carried_key,
		sealed,
	})
}

#[derive(Default)]
struct Parameters<'a> {
	version: Option<&'a str>,
	key: Option<&'a str>,
	sealed: Option<&'a str>,
}

impl<'a> Parameters<'a> {
	fn parse(query: &'a str) -> Result<Parameters<'a>, LinkError> {
		let mut parameters = Parameters::default();
		if query.is_empty() {
			return Ok(parameters);
		}
		for item in query.split('&') {
			let (name, value) = item.split_once('=').ok_or(LinkError::Query)?;
			if !value.bytes().all(is_base64url_byte) {
				return Err(LinkError::Query);
			}
			let slot = match name {
				"v" => &mut parameters.version,
				"k" => &mut parameters.key,
				"m" => &mut parameters.sealed,
				_ => return Err(LinkError::UnknownParameter),
			};
			if slot.replace(value).is_some() {
				return Err(LinkError::DuplicateParameter);
			}
		}
		Ok(parameters)
	}
}

fn is_base64url_byte(byte: u8) -> bool {
	byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
}

#[cfg(test)]
mod tests;

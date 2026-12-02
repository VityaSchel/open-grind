use std::collections::BTreeSet;
#[cfg(test)]
use std::net::SocketAddr;

use boring2::x509::X509;
use http::uri::{Scheme, Uri};
use relay_protocol::RelayKey;

use crate::keys::{ServerKeys, VapidKey};
use crate::transport::web_pki_roots;

const OFFICIAL_ORIGIN: &str = "https://push.opengrind.org";
const DIGEST_PREFIX: &str = "sha256:";
const DIGEST_HEX_LENGTH: usize = 64;

#[derive(Debug, Clone, Copy)]
pub struct ServerConfig<'a> {
	pub url: &'a str,
	pub anchors: Anchors<'a>,
}

#[derive(Debug, Clone, Copy)]
pub enum Anchors<'a> {
	Official(OfficialAnchors<'a>),
	Custom(CustomAnchors<'a>),
}

#[derive(Debug, Clone, Copy)]
pub struct OfficialAnchors<'a> {
	pub attestation_root_sha256: &'a str,
	pub approved_digests: &'a [&'a str],
	pub tokens_from: i64,
	pub project_id: &'a str,
}

#[derive(Debug, Clone, Copy)]
pub struct CustomAnchors<'a> {
	pub relay_key: &'a str,
	pub vapid_key: &'a str,
	#[cfg(feature = "e2e-root")]
	pub extra_root: Option<&'a [u8]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigError {
	Url,
	OfficialUrl,
	AttestationRoot,
	ApprovedDigest,
	TokensFrom,
	ProjectId,
	RelayKey,
	VapidKey,
	#[cfg(feature = "e2e-root")]
	ExtraRoot,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Endpoint {
	pub origin: String,
	pub authority: String,
	pub host: String,
	pub port: u16,
	#[cfg(test)]
	pub dialed: Option<SocketAddr>,
	#[cfg(debug_assertions)]
	pub connect: Option<String>,
}

pub(crate) struct Official {
	pub root_sha256: [u8; 32],
	pub approved_digests: BTreeSet<String>,
	pub tokens_from: i64,
	pub project_id: String,
	#[cfg(debug_assertions)]
	pub audience: Option<String>,
}

pub(crate) struct Custom {
	pub keys: ServerKeys,
	pub roots: Vec<X509>,
}

pub(crate) enum Trust {
	Official(Official),
	Custom(Custom),
}

pub(crate) const fn is_image_digest(digest: &str) -> bool {
	let (digest, prefix) = (digest.as_bytes(), DIGEST_PREFIX.as_bytes());
	if digest.len() != prefix.len() + DIGEST_HEX_LENGTH {
		return false;
	}
	let mut at = 0;
	while at < digest.len() {
		let fits = if at < prefix.len() {
			digest[at] == prefix[at]
		} else {
			matches!(digest[at], b'0'..=b'9' | b'a'..=b'f')
		};
		if !fits {
			return false;
		}
		at += 1;
	}
	true
}

impl Endpoint {
	pub(crate) fn parse(url: &str) -> Option<Endpoint> {
		let uri: Uri = url.parse().ok()?;
		let authority = uri.authority()?;
		let origin_only = matches!(uri.path(), "" | "/")
			&& uri.query().is_none()
			&& !authority.as_str().contains('@');
		if uri.scheme() != Some(&Scheme::HTTPS) || !origin_only {
			return None;
		}
		Some(Endpoint {
			origin: format!("https://{authority}"),
			authority: authority.as_str().to_owned(),
			host: authority
				.host()
				.trim_start_matches('[')
				.trim_end_matches(']')
				.to_owned(),
			port: authority.port_u16().unwrap_or(443),
			#[cfg(test)]
			dialed: None,
			#[cfg(debug_assertions)]
			connect: None,
		})
	}

	pub(crate) fn is_official(&self) -> bool {
		self.origin == OFFICIAL_ORIGIN
	}
}

impl Official {
	pub(crate) fn audience<'a>(&'a self, origin: &'a str) -> &'a str {
		#[cfg(debug_assertions)]
		if let Some(audience) = &self.audience {
			return audience;
		}
		origin
	}
}

impl Trust {
	pub(crate) fn parse(anchors: &Anchors<'_>) -> Result<Trust, ConfigError> {
		match anchors {
			Anchors::Official(official) => official_trust(official),
			Anchors::Custom(custom) => Ok(Trust::Custom(Custom {
				keys: ServerKeys {
					relay_key: RelayKey::from_hex(custom.relay_key)
						.ok_or(ConfigError::RelayKey)?,
					vapid_key: VapidKey::from_base64url(custom.vapid_key)
						.ok_or(ConfigError::VapidKey)?,
				},
				roots: custom_roots(custom)?,
			})),
		}
	}
}

#[cfg(not(feature = "e2e-root"))]
fn custom_roots(_: &CustomAnchors<'_>) -> Result<Vec<X509>, ConfigError> {
	Ok(web_pki_roots())
}

#[cfg(feature = "e2e-root")]
fn custom_roots(anchors: &CustomAnchors<'_>) -> Result<Vec<X509>, ConfigError> {
	let mut roots = web_pki_roots();
	if let Some(root) = anchors.extra_root {
		roots.push(
			X509::from_der(root)
				.or_else(|_| X509::from_pem(root))
				.map_err(|_| ConfigError::ExtraRoot)?,
		);
	}
	Ok(roots)
}

fn official_trust(anchors: &OfficialAnchors<'_>) -> Result<Trust, ConfigError> {
	let root_sha256 = sha256_from_hex(anchors.attestation_root_sha256)
		.ok_or(ConfigError::AttestationRoot)?;
	if !anchors
		.approved_digests
		.iter()
		.all(|digest| is_image_digest(digest))
	{
		return Err(ConfigError::ApprovedDigest);
	}
	if anchors.tokens_from < 0 {
		return Err(ConfigError::TokensFrom);
	}
	if anchors.project_id.is_empty() {
		return Err(ConfigError::ProjectId);
	}
	Ok(Trust::Official(Official {
		root_sha256,
		approved_digests: anchors
			.approved_digests
			.iter()
			.map(|&digest| digest.to_owned())
			.collect(),
		tokens_from: anchors.tokens_from,
		project_id: anchors.project_id.to_owned(),
		#[cfg(debug_assertions)]
		audience: None,
	}))
}

fn sha256_from_hex(text: &str) -> Option<[u8; 32]> {
	if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
		return None;
	}
	let mut digest = [0u8; 32];
	for (at, byte) in digest.iter_mut().enumerate() {
		*byte = u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).ok()?;
	}
	Some(digest)
}

#[cfg(test)]
mod tests;

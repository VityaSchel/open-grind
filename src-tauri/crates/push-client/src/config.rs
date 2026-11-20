use std::sync::{Mutex, PoisonError};

use boring2::x509::X509;
use http::uri::{Scheme, Uri};
use relay_protocol::RelayKey;
use release_signature::PublicKey;

use crate::allow_list::AllowList;
use crate::keys::{ServerKeys, VapidKey};
use crate::transport::web_pki_roots;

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
	pub release_key: &'a str,
	pub bootstrap: AllowListSnapshot<'a>,
	pub project_id: &'a str,
}

#[derive(Debug, Clone, Copy)]
pub struct AllowListSnapshot<'a> {
	pub sequence: u64,
	pub digests: &'a [&'a str],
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
	AttestationRoot,
	ReleaseKey,
	BootstrapDigest,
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
}

pub(crate) struct Official {
	pub root_sha256: [u8; 32],
	pub release_key: PublicKey,
	pub project_id: String,
	pub allow_list: Mutex<AllowList>,
}

pub(crate) enum Trust {
	Official(Official),
	Custom(ServerKeys),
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
		})
	}
}

impl Official {
	pub(crate) fn allows(&self, digest: &str) -> bool {
		self.allow_list
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.allows(digest)
	}

	pub(crate) fn adopt(&self, fetched: AllowList) {
		self.allow_list
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.adopt(fetched);
	}
}

impl Trust {
	pub(crate) fn parse(anchors: &Anchors<'_>) -> Result<Trust, ConfigError> {
		match anchors {
			Anchors::Official(official) => official_trust(official),
			Anchors::Custom(custom) => Ok(Trust::Custom(ServerKeys {
				relay_key: RelayKey::from_hex(custom.relay_key)
					.ok_or(ConfigError::RelayKey)?,
				vapid_key: VapidKey::from_base64url(custom.vapid_key)
					.ok_or(ConfigError::VapidKey)?,
			})),
		}
	}
}

#[cfg(not(feature = "e2e-root"))]
pub(crate) fn trusted_roots(_: &Anchors<'_>) -> Result<Vec<X509>, ConfigError> {
	Ok(web_pki_roots())
}

#[cfg(feature = "e2e-root")]
pub(crate) fn trusted_roots(
	anchors: &Anchors<'_>,
) -> Result<Vec<X509>, ConfigError> {
	let mut roots = web_pki_roots();
	if let Anchors::Custom(CustomAnchors {
		extra_root: Some(root),
		..
	}) = anchors
	{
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
	let release_key = PublicKey::from_published(anchors.release_key)
		.ok_or(ConfigError::ReleaseKey)?;
	let allow_list =
		AllowList::new(anchors.bootstrap.sequence, anchors.bootstrap.digests)
			.ok_or(ConfigError::BootstrapDigest)?;
	if anchors.project_id.is_empty() {
		return Err(ConfigError::ProjectId);
	}
	Ok(Trust::Official(Official {
		root_sha256,
		release_key,
		project_id: anchors.project_id.to_owned(),
		allow_list: Mutex::new(allow_list),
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

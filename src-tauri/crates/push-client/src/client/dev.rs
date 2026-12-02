use std::collections::BTreeSet;

use super::PushClient;
use crate::config::{is_image_digest, Trust};

const DEV_PROJECT: &str = "opengrind-push-dev";

pub(crate) const BUILT_TARGET: Option<DevTarget<'static>> = match (
	option_env!("OG_PUSH_DEV_CONNECT"),
	option_env!("OG_PUSH_DEV_DIGEST"),
) {
	(Some(connect), Some(digest)) => {
		assert!(
			is_dial_target(connect),
			"OG_PUSH_DEV_CONNECT must be an IP address or a host name"
		);
		assert!(
			is_image_digest(digest),
			"OG_PUSH_DEV_DIGEST must be sha256: and 64 lowercase hex digits"
		);
		Some(DevTarget { connect, digest })
	}
	(None, None) => None,
	_ => panic!("set OG_PUSH_DEV_CONNECT and OG_PUSH_DEV_DIGEST together"),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DevTarget<'a> {
	pub connect: &'a str,
	pub digest: &'a str,
}

fn dev_audience(origin: &str, project_id: &str) -> String {
	format!("{origin}/dev/{project_id}")
}

const fn is_dial_target(connect: &str) -> bool {
	let connect = connect.as_bytes();
	let mut at = 0;
	while at < connect.len() {
		let byte = connect[at];
		if !(byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b':'))
		{
			return false;
		}
		at += 1;
	}
	!connect.is_empty()
}

impl PushClient {
	pub(crate) fn toward(
		mut self,
		target: Option<DevTarget<'_>>,
	) -> PushClient {
		if let (Some(target), Trust::Official(official)) =
			(target, &mut self.trust)
		{
			official.project_id = DEV_PROJECT.to_owned();
			official.approved_digests =
				BTreeSet::from([target.digest.to_owned()]);
			official.audience =
				Some(dev_audience(&self.endpoint.origin, DEV_PROJECT));
			self.endpoint.connect = Some(target.connect.to_owned());
		}
		self
	}
}

#[cfg(test)]
mod tests;

#[cfg(all(feature = "e2e-root", not(debug_assertions)))]
compile_error!("e2e-root is for debug e2e builds only");

#[cfg(not(debug_assertions))]
const _: () = assert!(
	option_env!("OG_PUSH_DEV_CONNECT").is_none()
		&& option_env!("OG_PUSH_DEV_DIGEST").is_none(),
	"OG_PUSH_DEV_CONNECT and OG_PUSH_DEV_DIGEST are for debug builds only"
);

mod attestation;
mod client;
mod config;
mod error;
mod keys;
#[cfg(test)]
mod test_support;
mod transport;
#[cfg(test)]
mod trust_scan;
mod wire;

pub use client::{Answered, PushClient};
pub use config::{
	Anchors, ConfigError, CustomAnchors, OfficialAnchors, ServerConfig,
};
pub use error::{
	Claim, Conflict, GateFailure, PushError, RequestFault, Transient,
	VerificationFailure,
};
pub use keys::{ServerKeys, VapidKey};
pub use relay_protocol::Credential;
pub use wire::{
	Confirm, Confirmation, Destination, Lookup, LookupApp, Record,
	Registration, Subscription, Update,
};

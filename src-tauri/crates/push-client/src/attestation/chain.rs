use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use boring2::error::ErrorStack;
use boring2::hash::MessageDigest;
use boring2::pkey::{Id, PKey, Public};
use boring2::sha::sha256;
use boring2::sign::Verifier;
use boring2::stack::Stack;
use boring2::x509::store::X509StoreBuilder;
use boring2::x509::{X509StoreContext, X509};
use serde_json::Value;

use crate::error::VerificationFailure;

const CHAIN_LENGTH: usize = 3;

pub(super) fn leaf_key(
	x5c: Option<&Value>,
	root_sha256: &[u8; 32],
	now: i64,
) -> Result<PKey<Public>, VerificationFailure> {
	let [leaf, intermediate, root] =
		decode(x5c).ok_or(VerificationFailure::CertificateChain)?;
	if sha256(&root) != *root_sha256 {
		return Err(VerificationFailure::AttestationRoot);
	}
	let certificate = |der: &[u8]| {
		X509::from_der(der).map_err(|_| VerificationFailure::CertificateChain)
	};
	let leaf = certificate(&leaf)?;
	let key = leaf
		.public_key()
		.ok()
		.filter(|key| key.id() == Id::RSA)
		.ok_or(VerificationFailure::CertificateChain)?;
	let chained = chains_to_root(
		&leaf,
		certificate(&intermediate)?,
		certificate(&root)?,
		now,
	);
	if matches!(chained, Ok(true)) {
		Ok(key)
	} else {
		Err(VerificationFailure::CertificateChain)
	}
}

fn decode(x5c: Option<&Value>) -> Option<[Vec<u8>; CHAIN_LENGTH]> {
	x5c?.as_array()?
		.iter()
		.map(|entry| STANDARD.decode(entry.as_str()?).ok())
		.collect::<Option<Vec<Vec<u8>>>>()?
		.try_into()
		.ok()
}

fn chains_to_root(
	leaf: &X509,
	intermediate: X509,
	root: X509,
	now: i64,
) -> Result<bool, ErrorStack> {
	let mut store = X509StoreBuilder::new()?;
	store.add_cert(root)?;
	let store = store.build();
	let mut untrusted = Stack::new()?;
	untrusted.push(intermediate)?;
	X509StoreContext::new()?.init(&store, leaf, &untrusted, |context| {
		context.verify_param_mut().set_time(now as _);
		Ok(context.verify_cert()?
			&& context
				.chain()
				.is_some_and(|chain| chain.len() == CHAIN_LENGTH))
	})
}

pub(super) fn signature_matches(
	key: &PKey<Public>,
	signed: &str,
	signature: &[u8],
) -> bool {
	Verifier::new(MessageDigest::sha256(), key)
		.and_then(|mut verifier| {
			verifier.verify_oneshot(signature, signed.as_bytes())
		})
		.unwrap_or(false)
}

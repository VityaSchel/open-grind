use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use base64::Engine;
use relay_protocol::{open_aes128gcm, RelayKey, RelayMessage, SignedEnvelope};

use crate::backends::{Preferences, Unavailable, Vault};
use crate::group::LedgerFile;
use crate::group_store::{GroupStore, KeySlot};

const LENIENT: GeneralPurposeConfig = GeneralPurposeConfig::new()
	.with_decode_padding_mode(DecodePaddingMode::Indifferent);
const STANDARD: GeneralPurpose =
	GeneralPurpose::new(&alphabet::STANDARD, LENIENT);
const URL_SAFE: GeneralPurpose =
	GeneralPurpose::new(&alphabet::URL_SAFE, LENIENT);

pub struct Arrival<'a> {
	pub record: Option<&'a str>,
	pub committed_relay_key: Option<RelayKey>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
	pub slot: KeySlot,
	pub p256dh: String,
	pub message: RelayMessage,
	pub signature_hex: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unopened {
	NoRecord,
	Unpaired,
	Undecryptable,
	Malformed,
	Unverified,
}

impl<V: Vault, P: Preferences, F: LedgerFile> GroupStore<V, P, F> {
	pub fn open_record(
		&self,
		arrival: Arrival<'_>,
	) -> Result<Result<Opened, Unopened>, Unavailable> {
		let Some(record) = arrival.record.and_then(decoded) else {
			return Ok(Err(Unopened::NoRecord));
		};
		let committed = self.ua_keys(KeySlot::Committed)?;
		let setup = self.ua_keys(KeySlot::Setup)?;
		if committed.is_none() && setup.is_none() {
			return Ok(Err(Unopened::Unpaired));
		}
		let Some((slot, p256dh, plaintext)) =
			[(KeySlot::Committed, committed), (KeySlot::Setup, setup)]
				.into_iter()
				.find_map(|(slot, keys)| {
					let keys = keys?;
					let plaintext = open_aes128gcm(&record, &keys).ok()?;
					Some((slot, keys.p256dh(), plaintext))
				})
		else {
			return Ok(Err(Unopened::Undecryptable));
		};
		let Some(envelope) = SignedEnvelope::split(&plaintext) else {
			return Ok(Err(Unopened::Malformed));
		};
		let Some(message) = envelope.message() else {
			return Ok(Err(Unopened::Malformed));
		};
		let relay_key = match slot {
			KeySlot::Committed => arrival.committed_relay_key,
			KeySlot::Setup => self.setup_relay_key(),
		};
		if !relay_key.is_some_and(|key| envelope.verify(&key)) {
			return Ok(Err(Unopened::Unverified));
		}
		Ok(Ok(Opened {
			slot,
			p256dh,
			message,
			signature_hex: envelope.signature_hex(),
		}))
	}
}

fn decoded(record: &str) -> Option<Vec<u8>> {
	STANDARD
		.decode(record)
		.or_else(|_| URL_SAFE.decode(record))
		.ok()
		.filter(|record| !record.is_empty())
}

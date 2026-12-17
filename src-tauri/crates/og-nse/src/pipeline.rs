use push_store::{
	Arrival, GroupStore, KeySlot, Opened, Preferences, Proof, PushSettings,
	Unavailable, Unopened, Vault,
};
use relay_protocol::{
	decide, is_fresh, Decision, Ledger, Notify, PushKind, RelayMessage,
	Unwritten,
};

use crate::words::Words;

const MILLISECONDS_PER_SECOND: i64 = 1000;
const CHAT_THREAD_PREFIX: &str = "chat:";
const TAPS_THREAD: &str = "taps";
pub const HOUSEKEEPING_THREAD: &str = "og.housekeeping";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
	Original,
	Quiet(Quiet),
	Show(Shown),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Quiet {
	NoRecord,
	Unpaired,
	Undecryptable,
	Malformed,
	Unverified,
	Stale,
	Repeated,
	Broken,
	Resync,
	Stopping,
	Proof,
	Disabled,
	Ignored,
	Dismissed(Dismissal),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dismissal {
	Conversation(String),
	Senders(Vec<String>),
	Notification(String),
}

pub struct Delivered<'a> {
	pub thread: &'a str,
	pub sender_id: Option<&'a str>,
	pub notification_id: Option<&'a str>,
}

impl Dismissal {
	pub fn covers(&self, delivered: &Delivered<'_>) -> bool {
		match self {
			Dismissal::Conversation(conversation_id) => delivered
				.thread
				.strip_prefix(CHAT_THREAD_PREFIX)
				.is_some_and(|thread| thread == conversation_id),
			Dismissal::Senders(sender_ids) => {
				delivered.sender_id.is_some_and(|sender_id| {
					sender_ids.iter().any(|id| id == sender_id)
				})
			}
			Dismissal::Notification(notification_id) => {
				delivered.notification_id == Some(notification_id.as_str())
			}
		}
	}
}

pub struct DeliveredNotification<'a> {
	pub identifier: &'a str,
	pub delivered: Delivered<'a>,
}

/// Placeholders say nothing, so the one this push brings is the only one kept.
pub fn to_remove<'a>(
	delivered: &[DeliveredNotification<'a>],
	dismissal: Option<&Dismissal>,
) -> Vec<&'a str> {
	delivered
		.iter()
		.filter(|notification| {
			notification.delivered.thread == HOUSEKEEPING_THREAD
				|| dismissal.is_some_and(|dismissal| {
					dismissal.covers(&notification.delivered)
				})
		})
		.map(|notification| notification.identifier)
		.collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
	pub kind: PushKind,
	pub title: String,
	pub body: String,
	pub thread: String,
	pub notification_id: String,
	pub sender_id: Option<String>,
}

pub struct Delivery<'a, V, P> {
	pub record: Option<&'a str>,
	pub group: Result<Option<GroupStore<V, P>>, Unavailable>,
	pub now_seconds: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handled {
	pub outcome: Outcome,
	pub words: Words,
}

pub fn receive<V: Vault, P: Preferences>(
	delivery: Delivery<'_, V, P>,
) -> Handled {
	let store = match delivery.group {
		Ok(Some(store)) => store,
		Ok(None) => {
			return Handled {
				outcome: Outcome::Quiet(Quiet::Unpaired),
				words: Words::default(),
			}
		}
		Err(Unavailable) => {
			return Handled {
				outcome: Outcome::Original,
				words: Words::default(),
			}
		}
	};
	let settings = store.settings();
	let words = Words::for_language(settings.language.as_deref());
	let now_seconds = delivery.now_seconds;
	let ledger = Ledger::new(store, move || now_seconds);
	let outcome = verified(Verifying {
		record: delivery.record,
		ledger: &ledger,
		settings: &settings,
		words: &words,
		now_seconds,
	})
	.unwrap_or(Outcome::Original);
	Handled { outcome, words }
}

struct Verifying<'a, V, P> {
	record: Option<&'a str>,
	ledger: &'a Ledger<GroupStore<V, P>>,
	settings: &'a PushSettings,
	words: &'a Words,
	now_seconds: i64,
}

fn verified<V: Vault, P: Preferences>(
	Verifying {
		record,
		ledger,
		settings,
		words,
		now_seconds,
	}: Verifying<'_, V, P>,
) -> Result<Outcome, Unavailable> {
	let store = ledger.store();
	let opened = store.open_record(Arrival {
		record,
		committed_relay_key: ledger.relay_key(),
	})?;
	let Opened {
		slot,
		p256dh,
		message,
		signature_hex,
	} = match opened {
		Ok(opened) => opened,
		Err(unopened) => return Ok(Outcome::Quiet(quiet(unopened))),
	};
	if matches!(message, RelayMessage::Forgotten { .. }) {
		return Ok(Outcome::Quiet(Quiet::Ignored));
	}
	if !is_timely(&message, now_seconds) {
		return Ok(Outcome::Quiet(Quiet::Stale));
	}
	if ledger.stopping() {
		return Ok(Outcome::Quiet(Quiet::Stopping));
	}
	if ledger
		.seen_before(&signature_hex)
		.map_err(|Unwritten| Unavailable)?
	{
		return Ok(Outcome::Quiet(Quiet::Repeated));
	}
	Ok(match message {
		RelayMessage::Proof { code, .. } if slot == KeySlot::Setup => {
			store.store_proof(Proof {
				p256dh: &p256dh,
				code: &code,
			})?;
			Outcome::Quiet(Quiet::Proof)
		}
		RelayMessage::Proof { .. } => Outcome::Quiet(Quiet::Ignored),
		RelayMessage::Resync { .. } => Outcome::Quiet(Quiet::Resync),
		RelayMessage::Reenroll { .. } | RelayMessage::Forgotten { .. } => {
			Outcome::Quiet(Quiet::Ignored)
		}
		RelayMessage::Push { .. } if slot == KeySlot::Setup => {
			Outcome::Quiet(Quiet::Unpaired)
		}
		RelayMessage::Push { .. } if ledger.broken().is_some() => {
			Outcome::Quiet(Quiet::Broken)
		}
		RelayMessage::Push { .. } if !settings.enabled => {
			Outcome::Quiet(Quiet::Disabled)
		}
		RelayMessage::Push { ts, data } => decided(Deciding {
			decision: decide(&data, ts.saturating_mul(MILLISECONDS_PER_SECOND)),
			settings,
			words,
		}),
	})
}

fn is_timely(message: &RelayMessage, now_seconds: i64) -> bool {
	match message {
		RelayMessage::Reenroll { ts } | RelayMessage::Forgotten { ts, .. } => {
			is_fresh(*ts, now_seconds)
		}
		RelayMessage::Push { .. }
		| RelayMessage::Resync { .. }
		| RelayMessage::Proof { .. } => true,
	}
}

fn quiet(unopened: Unopened) -> Quiet {
	match unopened {
		Unopened::NoRecord => Quiet::NoRecord,
		Unopened::Unpaired => Quiet::Unpaired,
		Unopened::Undecryptable => Quiet::Undecryptable,
		Unopened::Malformed => Quiet::Malformed,
		Unopened::Unverified => Quiet::Unverified,
	}
}

struct Deciding<'a> {
	decision: Decision,
	settings: &'a PushSettings,
	words: &'a Words,
}

fn decided(
	Deciding {
		decision,
		settings,
		words,
	}: Deciding<'_>,
) -> Outcome {
	match decision {
		Decision::Notify(notify) if !settings.shows(notify.kind) => {
			Outcome::Quiet(Quiet::Disabled)
		}
		Decision::Notify(notify) => Outcome::Show(shown(notify, words)),
		Decision::DismissConversation { conversation_id } => Outcome::Quiet(
			Quiet::Dismissed(Dismissal::Conversation(conversation_id)),
		),
		Decision::DismissSender { sender_ids } => {
			Outcome::Quiet(Quiet::Dismissed(Dismissal::Senders(sender_ids)))
		}
		Decision::DismissNotification { dedupe_key } => Outcome::Quiet(
			Quiet::Dismissed(Dismissal::Notification(dedupe_key)),
		),
		Decision::Ignore => Outcome::Quiet(Quiet::Ignored),
	}
}

fn shown(notify: Notify, words: &Words) -> Shown {
	let thread = match notify.kind {
		PushKind::Message => format!(
			"{CHAT_THREAD_PREFIX}{}",
			notify.group_key.as_deref().unwrap_or(&notify.dedupe_key)
		),
		PushKind::Tap => TAPS_THREAD.to_owned(),
	};
	Shown {
		kind: notify.kind,
		title: notify.title.worded(|text| words.text(text)),
		body: notify.body.worded(|text| words.text(text)),
		thread,
		notification_id: notify.dedupe_key,
		sender_id: notify.sender_id,
	}
}

#[cfg(test)]
mod tests;

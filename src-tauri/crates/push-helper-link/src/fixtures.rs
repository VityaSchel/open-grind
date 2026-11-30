use relay_protocol::{Credential, Enrollment, RelayKey};
use serde_json::{json, Map, Value};

use crate::error::LinkError;
use crate::key::{AccountTag, PairingKey};
use crate::link::{read_link, seal_link, Route, SealedLink};
use crate::seal::{self, Nonce};

pub struct FakeHelper {
	key: PairingKey,
	account: AccountTag,
}

impl FakeHelper {
	pub fn taking(pair_link: &SealedLink) -> Result<FakeHelper, LinkError> {
		let read = read_link(pair_link.as_str())?;
		let key = read.carried_key.ok_or(LinkError::CannotOpen)?;
		let opened = seal::open(&key, read.route, &read.sealed)
			.ok_or(LinkError::CannotOpen)?;
		let request: Value = serde_json::from_slice(&opened)
			.map_err(|_| LinkError::CannotOpen)?;
		let account = request
			.get("account")
			.and_then(Value::as_str)
			.and_then(AccountTag::parse)
			.ok_or(LinkError::CannotOpen)?;
		Ok(FakeHelper { key, account })
	}

	pub fn paired(
		&self,
		counter: i64,
		enrollment: &Enrollment,
		relay_key: &RelayKey,
		fcm_token: Option<&str>,
	) -> Result<String, LinkError> {
		let Credential::AppKey(app_key) = &enrollment.credential else {
			return Err(LinkError::CannotOpen);
		};
		let mut members = Map::new();
		members.insert("n".to_owned(), json!(counter));
		members.insert("account".to_owned(), json!(self.account.as_str()));
		members.insert("type".to_owned(), json!("paired"));
		members.insert(
			"state".to_owned(),
			json!(if fcm_token.is_some() {
				"ready"
			} else {
				"registering"
			}),
		);
		members.insert("p256dh".to_owned(), json!(enrollment.p256dh));
		members.insert("appKey".to_owned(), json!(app_key));
		members.insert("relayKey".to_owned(), json!(relay_key.hex()));
		if let Some(token) = fcm_token {
			members.insert("fcmToken".to_owned(), json!(token));
		}
		self.answer(members)
	}

	pub fn later(
		&self,
		counter: i64,
		retry_after_seconds: Option<i64>,
	) -> Result<String, LinkError> {
		let mut members = Map::new();
		members.insert("n".to_owned(), json!(counter));
		members.insert("account".to_owned(), json!(self.account.as_str()));
		members.insert("type".to_owned(), json!("later"));
		if let Some(seconds) = retry_after_seconds {
			members.insert("retryAfter".to_owned(), json!(seconds));
		}
		self.answer(members)
	}

	fn answer(&self, members: Map<String, Value>) -> Result<String, LinkError> {
		seal_link(Route::PushHelper, &self.key, members, Nonce::Random)
			.map(SealedLink::into_string)
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::test_support::{
		relay_key, TestRelay, APP_KEY, FCM_TOKEN, P256DH,
	};
	use crate::{HelperLedger, HelperServer, HelperView};

	#[test]
	fn a_fake_helper_answers_the_pair_link_it_took() {
		let relay = TestRelay::new();
		let mut ledger = HelperLedger::new();
		let effects = ledger
			.turn_on(HelperServer::Official, None, &relay.kill_switch())
			.unwrap();
		let [crate::Effect::Open(pair)] = effects.as_slice() else {
			panic!("no pair link in {effects:?}");
		};
		let helper = FakeHelper::taking(pair).unwrap();
		let enrollment = Enrollment {
			to: None,
			p256dh: P256DH.to_owned(),
			credential: Credential::AppKey(APP_KEY.to_owned()),
		};
		let answer = helper
			.paired(1, &enrollment, &relay_key(), Some(FCM_TOKEN))
			.unwrap();
		ledger
			.receive(&answer, &relay.kill_switch(), "1234", 1_795_000_000)
			.unwrap();
		assert_eq!(ledger.view(), HelperView::Paired);
		assert_eq!(relay.enrollment(), Some(enrollment));
	}
}

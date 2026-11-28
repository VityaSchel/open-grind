use std::future::Future;
use std::time::Duration;

use grindr::Method;
use relay_protocol::{RelayAnswer, TokenRegistry};
use serde::Serialize;
use tokio::sync::oneshot;

const REGISTER_PATH: &str = "/v3/gcm-push-tokens";
const UNREGISTER_PATH: &str = "/v3/push-tokens/";

pub(super) trait Spawner: Clone + Send + Sync + 'static {
	fn spawn(&self, task: impl Future<Output = ()> + Send + 'static);
}

pub(super) fn detached<T: Send + 'static>(
	spawner: &impl Spawner,
	task: impl Future<Output = T> + Send + 'static,
) -> oneshot::Receiver<T> {
	let (sender, receiver) = oneshot::channel();
	spawner.spawn(async move {
		sender.send(task.await).ok();
	});
	receiver
}

pub(super) async fn within<T>(
	limit: Duration,
	answer: oneshot::Receiver<T>,
) -> Option<T> {
	tokio::time::timeout(limit, answer).await.ok()?.ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Account {
	Paired,
	Changed,
	Unknown,
}

pub(super) trait GrindrCalls: Clone + Send + Sync + 'static {
	fn account(&self, profile_id: &str) -> Account;

	fn send(
		&self,
		request: TokenRequest,
	) -> impl Future<Output = Option<u16>> + Send;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TokenCall {
	Register,
	Unregister,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TokenRequest {
	pub(super) method: Method,
	pub(super) path: String,
	pub(super) body: Option<Registration>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Registration {
	vendor_provided_identifier: String,
	token: String,
}

impl Registration {
	fn of(token: &str) -> Option<Registration> {
		let printable = token.bytes().all(|byte| (0x21..=0x7E).contains(&byte));
		let (identifier, rest) = token.split_once(':')?;
		(printable && !identifier.is_empty() && !rest.is_empty()).then(|| {
			Registration {
				vendor_provided_identifier: identifier.to_owned(),
				token: token.to_owned(),
			}
		})
	}
}

impl TokenCall {
	pub(super) fn request(self, token: &str) -> Option<TokenRequest> {
		match self {
			TokenCall::Register => {
				Registration::of(token).map(|registration| TokenRequest {
					method: Method::POST,
					path: REGISTER_PATH.to_owned(),
					body: Some(registration),
				})
			}
			TokenCall::Unregister => Some(TokenRequest {
				method: Method::DELETE,
				path: unregister_path(token),
				body: None,
			}),
		}
	}

	pub(super) fn answer(self, status: u16) -> RelayAnswer {
		let succeeded = (200..300).contains(&status);
		let accepted = match self {
			TokenCall::Register => succeeded,
			TokenCall::Unregister => succeeded || status == 404,
		};
		if accepted {
			RelayAnswer::Accepted
		} else {
			RelayAnswer::Retryable
		}
	}
}

fn unregister_path(token: &str) -> String {
	let encoded: String = token
		.bytes()
		.map(|byte| match byte {
			b'A'..=b'Z'
			| b'a'..=b'z'
			| b'0'..=b'9'
			| b'-'
			| b'_'
			| b'.'
			| b'!'
			| b'~'
			| b'*'
			| b'\''
			| b'('
			| b')' => char::from(byte).to_string(),
			_ => format!("%{byte:02X}"),
		})
		.collect();
	format!("{UNREGISTER_PATH}{encoded}")
}

pub(super) async fn answered<C: GrindrCalls>(
	calls: C,
	call: TokenCall,
	token: String,
	profile_id: String,
) -> RelayAnswer {
	match calls.account(&profile_id) {
		Account::Paired => {}
		Account::Changed => return RelayAnswer::AccountChanged,
		Account::Unknown => return RelayAnswer::Retryable,
	}
	let Some(request) = call.request(&token) else {
		return RelayAnswer::Retryable;
	};
	match calls.send(request).await {
		Some(status) => call.answer(status),
		None => RelayAnswer::Retryable,
	}
}

pub(super) struct GrindrRegistry<C, P> {
	pub(super) calls: C,
	pub(super) spawner: P,
}

impl<C: GrindrCalls, P: Spawner> TokenRegistry for GrindrRegistry<C, P> {
	fn register(
		&self,
		token: &str,
		profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send {
		answered(
			self.calls.clone(),
			TokenCall::Register,
			token.to_owned(),
			profile_id.to_owned(),
		)
	}

	fn unregister(
		&self,
		token: &str,
		profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send {
		answered(
			self.calls.clone(),
			TokenCall::Unregister,
			token.to_owned(),
			profile_id.to_owned(),
		)
	}

	fn unregister_within(
		&self,
		token: &str,
		profile_id: &str,
		limit_ms: i64,
	) -> impl Future<Output = Option<RelayAnswer>> + Send {
		let answer = detached(
			&self.spawner,
			answered(
				self.calls.clone(),
				TokenCall::Unregister,
				token.to_owned(),
				profile_id.to_owned(),
			),
		);
		let limit = Duration::from_millis(u64::try_from(limit_ms).unwrap_or(0));
		within(limit, answer)
	}
}

#[cfg(test)]
mod tests;

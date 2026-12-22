use std::future::{pending, Future};

use tokio::sync::watch;

use super::{signed_in_as, Outcome};
use crate::api::push::token_calls::TokenCall;

type Sessions = watch::Receiver<Option<grindr::Session>>;

pub(super) async fn settle(
	call: TokenCall,
	sessions: Sessions,
	profile_id: &str,
	answered: impl Future<Output = Option<u16>>,
	withdraw: impl Future<Output = Option<u16>>,
) -> Outcome {
	match call {
		TokenCall::Register => {
			registered(sessions, profile_id, answered.await, withdraw).await
		}
		TokenCall::Unregister => tokio::select! {
			biased;
			() = account_left(sessions, profile_id) => Outcome::Refused,
			status = answered => settled_by(call, status),
		},
	}
}

async fn registered(
	sessions: Sessions,
	profile_id: &str,
	status: Option<u16>,
	withdraw: impl Future<Output = Option<u16>>,
) -> Outcome {
	let outcome = settled_by(TokenCall::Register, status);
	let (still_ours, anyone) = {
		let session = sessions.borrow();
		(
			signed_in_as(session.as_ref(), profile_id),
			session.is_some(),
		)
	};
	if outcome != Outcome::Done || still_ours {
		return outcome;
	}
	let withdrawn = anyone
		&& withdraw
			.await
			.is_some_and(|status| TokenCall::Unregister.accepts(status));
	tracing::warn!(
		"[relay] a registration landed after the account changed; withdrawn: {withdrawn}"
	);
	Outcome::Refused
}

fn settled_by(call: TokenCall, status: Option<u16>) -> Outcome {
	match status {
		Some(status) if call.accepts(status) => Outcome::Done,
		Some(status) => {
			tracing::warn!("[relay] {call:?} answered {status}");
			Outcome::Retry
		}
		None => {
			tracing::warn!("[relay] {call:?} did not reach Grindr");
			Outcome::Retry
		}
	}
}

async fn account_left(mut sessions: Sessions, profile_id: &str) {
	let left = sessions
		.wait_for(|session| !signed_in_as(session.as_ref(), profile_id))
		.await
		.is_ok();
	if !left {
		pending::<()>().await;
	}
}

#[cfg(test)]
mod tests;

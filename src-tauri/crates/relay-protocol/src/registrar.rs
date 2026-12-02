use std::collections::BTreeSet;
use std::future::Future;

use crate::ledger::{Ledger, RelayBreak, Store};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayAnswer {
	Accepted,
	Retryable,
	AccountChanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayOutcome {
	Done,
	Failed,
	AccountChanged,
	Unpaired,
}

pub trait TokenRegistry {
	fn register(
		&self,
		token: &str,
		profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send;

	fn unregister(
		&self,
		token: &str,
		profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send;
}

pub struct Registrar<'a, S, R> {
	ledger: &'a Ledger<S>,
	registry: &'a R,
}

impl<'a, S: Store, R: TokenRegistry> Registrar<'a, S, R> {
	pub fn new(ledger: &'a Ledger<S>, registry: &'a R) -> Registrar<'a, S, R> {
		Registrar { ledger, registry }
	}

	pub async fn register(&self) -> RelayOutcome {
		self.delete_orphans().await;
		let ledger = self.ledger;
		let Some(instance) = ledger.instance() else {
			return RelayOutcome::Unpaired;
		};
		if !ledger.paired() || ledger.broken().is_some() {
			return RelayOutcome::Unpaired;
		}
		let (Some(token), Some(profile_id)) =
			(ledger.fcm_token(), ledger.profile_id())
		else {
			return RelayOutcome::Unpaired;
		};
		ledger.registration_starting(&token);
		match self.registry.register(&token, &profile_id).await {
			RelayAnswer::Accepted => {
				ledger.record_registered(&token);
				let retired = self
					.delete_each(
						&instance,
						&profile_id,
						ledger.pending_delete(),
					)
					.await;
				if retired == RelayOutcome::AccountChanged {
					retired
				} else {
					RelayOutcome::Done
				}
			}
			RelayAnswer::AccountChanged => self.account_changed(&instance),
			RelayAnswer::Retryable => RelayOutcome::Failed,
		}
	}

	pub async fn unregister_all(&self) -> RelayOutcome {
		let orphan_deletion = self.delete_orphans().await;
		let (Some(instance), Some(profile_id)) =
			(self.ledger.instance(), self.ledger.profile_id())
		else {
			return orphan_deletion;
		};
		let paired_deletion = self
			.delete_each(&instance, &profile_id, self.ledger.every_token())
			.await;
		if paired_deletion == RelayOutcome::Done {
			orphan_deletion
		} else {
			paired_deletion
		}
	}

	pub async fn delete_orphans(&self) -> RelayOutcome {
		let Some(orphans) = self.ledger.orphans() else {
			return RelayOutcome::Done;
		};
		let mut undeleted = false;
		for token in &orphans.tokens {
			match self.registry.unregister(token, &orphans.profile_id).await {
				RelayAnswer::Accepted => self.ledger.orphan_deleted(token),
				RelayAnswer::AccountChanged => {
					self.ledger.drop_orphans(Some(&orphans.profile_id));
					return RelayOutcome::Done;
				}
				RelayAnswer::Retryable => undeleted = true,
			}
		}
		if undeleted {
			RelayOutcome::Failed
		} else {
			RelayOutcome::Done
		}
	}

	async fn delete_each(
		&self,
		instance: &str,
		profile_id: &str,
		tokens: BTreeSet<String>,
	) -> RelayOutcome {
		let mut undeleted = false;
		for token in &tokens {
			match self.registry.unregister(token, profile_id).await {
				RelayAnswer::Accepted => self.ledger.record_deleted(token),
				RelayAnswer::AccountChanged => {
					return self.account_changed(instance)
				}
				RelayAnswer::Retryable => undeleted = true,
			}
		}
		if undeleted {
			RelayOutcome::Failed
		} else {
			RelayOutcome::Done
		}
	}

	fn account_changed(&self, instance: &str) -> RelayOutcome {
		self.ledger
			.mark_broken(RelayBreak::AccountChanged, instance, None);
		RelayOutcome::AccountChanged
	}
}

#[cfg(test)]
mod tests;

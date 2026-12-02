use std::collections::BTreeSet;
use std::path::Path;

use push_store::{Group, Preference, Preferences, Unavailable, Vault};

pub(super) const HELPER_DIRECTORY: &str = "push-helper";
pub(super) const ACCOUNT_PREFIX: &str = "push-helper.relay.";

pub(super) struct AppVault<V>(V);

impl<V: Vault> Vault for AppVault<V> {
	fn read(&self, account: &str) -> Result<Option<Vec<u8>>, Unavailable> {
		self.0.read(&app_account(account))
	}

	fn write(&self, account: &str, secret: &[u8]) -> Result<(), Unavailable> {
		self.0.write(&app_account(account), secret)
	}

	fn delete(&self, account: &str) -> Result<(), Unavailable> {
		self.0.delete(&app_account(account))
	}
}

fn app_account(account: &str) -> String {
	format!("{ACCOUNT_PREFIX}{account}")
}

pub(super) struct NoPreferences;

impl Preferences for NoPreferences {
	fn keys(&self) -> BTreeSet<String> {
		BTreeSet::new()
	}

	fn contains(&self, _key: &str) -> bool {
		false
	}

	fn text(&self, _key: &str) -> Option<String> {
		None
	}

	fn number(&self, _key: &str) -> Option<i64> {
		None
	}

	fn flag(&self, _key: &str) -> Option<bool> {
		None
	}

	fn list(&self, _key: &str) -> Option<Vec<String>> {
		None
	}

	fn put(&self, _key: &str, _value: Preference) {}

	fn remove(&self, _key: &str) {}
}

pub(super) fn app_group<V: Vault>(
	vault: V,
	app_data: &Path,
) -> Group<AppVault<V>, NoPreferences> {
	Group {
		vault: AppVault(vault),
		preferences: NoPreferences,
		directory: app_data.join(HELPER_DIRECTORY),
	}
}

#[cfg(test)]
mod tests;

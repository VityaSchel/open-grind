mod backends;
mod group;
mod group_store;
mod inbox;
#[cfg(target_os = "ios")]
mod ios;
#[cfg(any(test, feature = "test-support"))]
pub mod memory;
#[cfg(test)]
mod scratch;
mod sealing;
mod settings;
mod table;

pub use backends::{Preference, Preferences, Unavailable, Vault};
pub use group::{
	Group, GroupFile, LedgerFile, PUSH_KEY_DIRECTORY, PUSH_KEY_FILE,
	PUSH_LEDGER_FILE, PUSH_LOCK_FILE,
};
pub use group_store::{GroupStore, KeySlot, Proof, Setup};
pub use inbox::{Arrival, Opened, Unopened};
#[cfg(target_os = "ios")]
pub use ios::{group_container, shared_group, Keychain, Suite};
pub use sealing::SealingKey;
pub use settings::PushSettings;

pub const APP_GROUP: &str = env!("OPEN_GRIND_APP_GROUP");
pub const KEYCHAIN_SERVICE: &str = "org.opengrind.app.push";

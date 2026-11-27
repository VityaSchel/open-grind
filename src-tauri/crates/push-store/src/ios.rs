use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::path::PathBuf;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::AnyThread;
use objc2_foundation::{
	NSArray, NSFileManager, NSNumber, NSString, NSUserDefaults,
};
use security_framework::access_control::{ProtectionMode, SecAccessControl};
use security_framework::passwords::{
	delete_generic_password_options, generic_password,
	set_generic_password_options, PasswordOptions,
};
use security_framework_sys::base::errSecItemNotFound;

use crate::backends::{Preference, Preferences, Unavailable, Vault};
use crate::group::{Group, PUSH_KEY_DIRECTORY, PUSH_LOCK_FILE};
use crate::{APP_GROUP, KEYCHAIN_SERVICE};

pub struct Keychain;

fn item(account: &str) -> PasswordOptions {
	let mut options =
		PasswordOptions::new_generic_password(KEYCHAIN_SERVICE, account);
	options.set_access_group(APP_GROUP);
	options
}

impl Vault for Keychain {
	fn read(&self, account: &str) -> Result<Option<Vec<u8>>, Unavailable> {
		match generic_password(item(account)) {
			Ok(secret) => Ok(Some(secret)),
			Err(error) if error.code() == errSecItemNotFound => Ok(None),
			Err(_) => Err(Unavailable),
		}
	}

	fn write(&self, account: &str, secret: &[u8]) -> Result<(), Unavailable> {
		let mut options = item(account);
		let access = SecAccessControl::create_with_protection(
			Some(ProtectionMode::AccessibleAfterFirstUnlockThisDeviceOnly),
			0,
		)
		.map_err(|_| Unavailable)?;
		options.set_access_control(access);
		set_generic_password_options(secret, options).map_err(|_| Unavailable)
	}

	fn delete(&self, account: &str) -> Result<(), Unavailable> {
		match delete_generic_password_options(item(account)) {
			Ok(()) => Ok(()),
			Err(error) if error.code() == errSecItemNotFound => Ok(()),
			Err(_) => Err(Unavailable),
		}
	}
}

pub struct Suite;

fn defaults() -> Option<Retained<NSUserDefaults>> {
	NSUserDefaults::initWithSuiteName(
		NSUserDefaults::alloc(),
		Some(&NSString::from_str(APP_GROUP)),
	)
}

fn stored(key: &str) -> Option<Retained<AnyObject>> {
	defaults()?.objectForKey(&NSString::from_str(key))
}

impl Preferences for Suite {
	fn keys(&self) -> BTreeSet<String> {
		let Some(domain) = defaults().and_then(|defaults| {
			defaults.persistentDomainForName(&NSString::from_str(APP_GROUP))
		}) else {
			return BTreeSet::new();
		};
		domain.allKeys().iter().map(|key| key.to_string()).collect()
	}

	fn contains(&self, key: &str) -> bool {
		stored(key).is_some()
	}

	fn text(&self, key: &str) -> Option<String> {
		Some(stored(key)?.downcast::<NSString>().ok()?.to_string())
	}

	fn number(&self, key: &str) -> Option<i64> {
		Some(stored(key)?.downcast::<NSNumber>().ok()?.longLongValue())
	}

	fn flag(&self, key: &str) -> Option<bool> {
		Some(stored(key)?.downcast::<NSNumber>().ok()?.boolValue())
	}

	fn list(&self, key: &str) -> Option<Vec<String>> {
		let list = defaults()?.stringArrayForKey(&NSString::from_str(key))?;
		Some(list.iter().map(|item| item.to_string()).collect())
	}

	fn put(&self, key: &str, value: Preference) {
		let Some(defaults) = defaults() else {
			return;
		};
		let object: Retained<AnyObject> = match value {
			Preference::Text(text) => NSString::from_str(&text).into(),
			Preference::Number(number) => NSNumber::new_i64(number).into(),
			Preference::Flag(flag) => NSNumber::new_bool(flag).into(),
			Preference::List(list) => {
				let items: Vec<Retained<NSString>> =
					list.iter().map(|item| NSString::from_str(item)).collect();
				NSArray::from_retained_slice(&items).into()
			}
		};
		unsafe {
			defaults.setObject_forKey(Some(&object), &NSString::from_str(key));
		}
	}

	fn remove(&self, key: &str) {
		if let Some(defaults) = defaults() {
			defaults.removeObjectForKey(&NSString::from_str(key));
		}
	}

	fn exclusively<T>(
		&self,
		work: impl FnOnce() -> T,
	) -> Result<T, Unavailable> {
		let directory = group_container()
			.ok_or(Unavailable)?
			.join(PUSH_KEY_DIRECTORY);
		fs::create_dir_all(&directory).map_err(|_| Unavailable)?;
		let lock = OpenOptions::new()
			.create(true)
			.truncate(false)
			.write(true)
			.open(directory.join(PUSH_LOCK_FILE))
			.map_err(|_| Unavailable)?;
		lock.lock().map_err(|_| Unavailable)?;
		Ok(work())
	}
}

pub fn group_container() -> Option<PathBuf> {
	NSFileManager::defaultManager()
		.containerURLForSecurityApplicationGroupIdentifier(
			&NSString::from_str(APP_GROUP),
		)?
		.to_file_path()
}

pub fn shared_group() -> Option<Group<Keychain, Suite>> {
	Some(Group {
		vault: Keychain,
		preferences: Suite,
		directory: group_container()?.join(PUSH_KEY_DIRECTORY),
	})
}

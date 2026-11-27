use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

use crate::backends::{Preference, Preferences, Unavailable, Vault};

#[derive(Default)]
pub struct MemoryVault {
	items: RefCell<BTreeMap<String, Vec<u8>>>,
	locked: Cell<bool>,
	read_only: Cell<bool>,
}

impl MemoryVault {
	pub fn lock(&self) {
		self.locked.set(true);
	}

	pub fn refuse_writes(&self) {
		self.read_only.set(true);
	}

	pub fn unlock(&self) {
		self.locked.set(false);
	}

	pub fn item(&self, account: &str) -> Option<Vec<u8>> {
		self.items.borrow().get(account).cloned()
	}

	pub fn accounts(&self) -> BTreeSet<String> {
		self.items.borrow().keys().cloned().collect()
	}

	fn available(&self) -> Result<(), Unavailable> {
		if self.locked.get() {
			Err(Unavailable)
		} else {
			Ok(())
		}
	}
}

impl Vault for MemoryVault {
	fn read(&self, account: &str) -> Result<Option<Vec<u8>>, Unavailable> {
		self.available()?;
		Ok(self.item(account))
	}

	fn write(&self, account: &str, secret: &[u8]) -> Result<(), Unavailable> {
		self.available()?;
		if self.read_only.get() {
			return Err(Unavailable);
		}
		self.items
			.borrow_mut()
			.insert(account.to_owned(), secret.to_vec());
		Ok(())
	}

	fn delete(&self, account: &str) -> Result<(), Unavailable> {
		self.available()?;
		self.items.borrow_mut().remove(account);
		Ok(())
	}
}

#[derive(Default)]
pub struct MemoryPreferences {
	values: RefCell<BTreeMap<String, Preference>>,
	writes: Cell<usize>,
	killed: Cell<bool>,
}

impl MemoryPreferences {
	pub fn value(&self, key: &str) -> Option<Preference> {
		self.values.borrow().get(key).cloned()
	}

	pub fn writes(&self) -> usize {
		self.writes.get()
	}

	pub fn kill_writes(&self) {
		self.killed.set(true);
	}

	pub fn revive(&self) {
		self.killed.set(false);
	}

	fn written(&self) {
		assert!(!self.killed.get(), "killed before the suite write");
		self.writes.set(self.writes.get() + 1);
	}
}

impl Preferences for MemoryPreferences {
	fn keys(&self) -> BTreeSet<String> {
		self.values.borrow().keys().cloned().collect()
	}

	fn contains(&self, key: &str) -> bool {
		self.values.borrow().contains_key(key)
	}

	fn text(&self, key: &str) -> Option<String> {
		match self.value(key)? {
			Preference::Text(text) => Some(text),
			_ => None,
		}
	}

	fn number(&self, key: &str) -> Option<i64> {
		match self.value(key)? {
			Preference::Number(number) => Some(number),
			_ => None,
		}
	}

	fn flag(&self, key: &str) -> Option<bool> {
		match self.value(key)? {
			Preference::Flag(flag) => Some(flag),
			_ => None,
		}
	}

	fn list(&self, key: &str) -> Option<Vec<String>> {
		match self.value(key)? {
			Preference::List(list) => Some(list),
			_ => None,
		}
	}

	fn put(&self, key: &str, value: Preference) {
		self.written();
		self.values.borrow_mut().insert(key.to_owned(), value);
	}

	fn remove(&self, key: &str) {
		self.written();
		self.values.borrow_mut().remove(key);
	}

	fn exclusively<T>(
		&self,
		work: impl FnOnce() -> T,
	) -> Result<T, Unavailable> {
		Ok(work())
	}
}

use std::collections::BTreeSet;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unavailable;

impl fmt::Display for Unavailable {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str("the shared push storage is unavailable")
	}
}

impl std::error::Error for Unavailable {}

pub trait Vault {
	fn read(&self, account: &str) -> Result<Option<Vec<u8>>, Unavailable>;

	fn write(&self, account: &str, secret: &[u8]) -> Result<(), Unavailable>;

	fn delete(&self, account: &str) -> Result<(), Unavailable>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Preference {
	Text(String),
	Number(i64),
	Flag(bool),
	List(Vec<String>),
}

pub trait Preferences {
	fn keys(&self) -> BTreeSet<String>;

	fn contains(&self, key: &str) -> bool;

	fn text(&self, key: &str) -> Option<String>;

	fn number(&self, key: &str) -> Option<i64>;

	fn flag(&self, key: &str) -> Option<bool>;

	fn list(&self, key: &str) -> Option<Vec<String>>;

	fn put(&self, key: &str, value: Preference);

	fn remove(&self, key: &str);

	fn exclusively<T>(
		&self,
		work: impl FnOnce() -> T,
	) -> Result<T, Unavailable>;
}

impl<T: Vault + ?Sized> Vault for &T {
	fn read(&self, account: &str) -> Result<Option<Vec<u8>>, Unavailable> {
		(**self).read(account)
	}

	fn write(&self, account: &str, secret: &[u8]) -> Result<(), Unavailable> {
		(**self).write(account, secret)
	}

	fn delete(&self, account: &str) -> Result<(), Unavailable> {
		(**self).delete(account)
	}
}

impl<T: Preferences + ?Sized> Preferences for &T {
	fn keys(&self) -> BTreeSet<String> {
		(**self).keys()
	}

	fn contains(&self, key: &str) -> bool {
		(**self).contains(key)
	}

	fn text(&self, key: &str) -> Option<String> {
		(**self).text(key)
	}

	fn number(&self, key: &str) -> Option<i64> {
		(**self).number(key)
	}

	fn flag(&self, key: &str) -> Option<bool> {
		(**self).flag(key)
	}

	fn list(&self, key: &str) -> Option<Vec<String>> {
		(**self).list(key)
	}

	fn put(&self, key: &str, value: Preference) {
		(**self).put(key, value);
	}

	fn remove(&self, key: &str) {
		(**self).remove(key);
	}

	fn exclusively<U>(
		&self,
		work: impl FnOnce() -> U,
	) -> Result<U, Unavailable> {
		(**self).exclusively(work)
	}
}

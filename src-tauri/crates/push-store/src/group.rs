use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::backends::{Preferences, Unavailable, Vault};
use crate::group_store::{erase_shared, GroupStore};
use crate::sealing::SealingKey;

pub const PUSH_KEY_DIRECTORY: &str = "Library/Application Support";
pub const PUSH_KEY_FILE: &str = "push.key";
pub const PUSH_LOCK_FILE: &str = "push.lock";
pub const PUSH_LEDGER_FILE: &str = "push.ledger";
pub const PUSH_LEDGER_DAMAGED: &str = "push.ledger.damaged";
const PUSH_LEDGER_TEMP: &str = "push.ledger.tmp";
const PRIVATE: u32 = 0o600;
#[cfg(any(target_os = "ios", target_os = "macos"))]
pub(crate) const GET_PROTECTION_CLASS: libc::c_int = 63;
#[cfg(any(target_os = "ios", target_os = "macos"))]
pub(crate) const SET_PROTECTION_CLASS: libc::c_int = 64;
#[cfg(any(target_os = "ios", target_os = "macos"))]
pub(crate) const UNTIL_FIRST_UNLOCK: libc::c_int = 3;

#[cfg(any(target_os = "ios", target_os = "macos"))]
fn readable_after_first_unlock(file: &File) -> io::Result<()> {
	use std::os::fd::AsRawFd;
	let descriptor = file.as_raw_fd();
	kept_readable(
		|| {
			let class =
				unsafe { libc::fcntl(descriptor, GET_PROTECTION_CLASS) };
			if class == -1 {
				Err(io::Error::last_os_error())
			} else {
				Ok(class)
			}
		},
		|| {
			let set = unsafe {
				libc::fcntl(
					descriptor,
					SET_PROTECTION_CLASS,
					UNTIL_FIRST_UNLOCK,
				)
			};
			if set == -1 {
				Err(io::Error::last_os_error())
			} else {
				Ok(())
			}
		},
	)
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
fn kept_readable(
	class: impl FnOnce() -> io::Result<libc::c_int>,
	set: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
	match class() {
		Ok(UNTIL_FIRST_UNLOCK) => Ok(()),
		Ok(_) => set(),
		Err(error) if classes_unsupported(&error) => Ok(()),
		Err(error) => Err(error),
	}
}

#[cfg(target_os = "macos")]
fn classes_unsupported(error: &io::Error) -> bool {
	matches!(
		error.raw_os_error(),
		Some(libc::ENOTSUP) | Some(libc::EOPNOTSUPP)
	)
}

#[cfg(target_os = "ios")]
fn classes_unsupported(_error: &io::Error) -> bool {
	false
}

#[cfg(any(target_os = "android", target_os = "linux", target_os = "windows"))]
fn readable_after_first_unlock(_file: &File) -> io::Result<()> {
	Ok(())
}

pub trait LedgerFile {
	type Held;

	fn hold(&self) -> Result<Self::Held, Unavailable>;

	fn read(&self) -> Result<Option<Vec<u8>>, Unavailable>;

	fn replace(&self, bytes: &[u8]) -> Result<(), Unavailable>;

	fn keep_damaged(&self) -> Result<(), Unavailable>;

	fn remove(&self) -> Result<(), Unavailable>;
}

pub struct GroupFile {
	directory: PathBuf,
}

impl GroupFile {
	pub fn new(directory: PathBuf) -> GroupFile {
		GroupFile { directory }
	}
}

impl LedgerFile for GroupFile {
	type Held = File;

	fn hold(&self) -> Result<File, Unavailable> {
		fs::create_dir_all(&self.directory).map_err(|_| Unavailable)?;
		let lock = OpenOptions::new()
			.create(true)
			.truncate(false)
			.write(true)
			.mode(PRIVATE)
			.open(self.directory.join(PUSH_LOCK_FILE))
			.map_err(|_| Unavailable)?;
		readable_after_first_unlock(&lock).map_err(|_| Unavailable)?;
		lock.lock().map_err(|_| Unavailable)?;
		Ok(lock)
	}

	fn read(&self) -> Result<Option<Vec<u8>>, Unavailable> {
		match fs::read(self.directory.join(PUSH_LEDGER_FILE)) {
			Ok(bytes) => Ok(Some(bytes)),
			Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
			Err(_) => Err(Unavailable),
		}
	}

	fn replace(&self, bytes: &[u8]) -> Result<(), Unavailable> {
		let temp = self.directory.join(PUSH_LEDGER_TEMP);
		match fs::remove_file(&temp) {
			Ok(()) => {}
			Err(error) if error.kind() == io::ErrorKind::NotFound => {}
			Err(_) => return Err(Unavailable),
		}
		OpenOptions::new()
			.write(true)
			.create_new(true)
			.mode(PRIVATE)
			.open(&temp)
			.and_then(|mut file| {
				readable_after_first_unlock(&file)?;
				file.write_all(bytes)?;
				file.sync_all()
			})
			.and_then(|()| {
				fs::rename(&temp, self.directory.join(PUSH_LEDGER_FILE))
			})
			.map_err(|_| Unavailable)
	}

	fn keep_damaged(&self) -> Result<(), Unavailable> {
		kept_aside(
			&self.directory.join(PUSH_LEDGER_FILE),
			&self.directory.join(PUSH_LEDGER_DAMAGED),
			|ledger, damaged| fs::hard_link(ledger, damaged),
		)
		.map_err(|_| Unavailable)
	}

	fn remove(&self) -> Result<(), Unavailable> {
		[PUSH_LEDGER_FILE, PUSH_LEDGER_DAMAGED]
			.iter()
			.try_for_each(|name| {
				match fs::remove_file(self.directory.join(name)) {
					Ok(()) => Ok(()),
					Err(error) if error.kind() == io::ErrorKind::NotFound => {
						Ok(())
					}
					Err(_) => Err(Unavailable),
				}
			})
	}
}

pub struct Group<V, P> {
	pub vault: V,
	pub preferences: P,
	pub directory: PathBuf,
}

impl<V: Vault, P: Preferences> Group<V, P> {
	pub fn open_for_app(self) -> Result<GroupStore<V, P>, String> {
		let sealing = match read_push_key(&self.directory) {
			Ok(Some(sealing)) => sealing,
			Ok(None) => self.start_over()?,
			Err(Unavailable) => {
				return Err("could not read the push key".to_owned());
			}
		};
		Ok(GroupStore::new(
			self.vault,
			self.preferences,
			sealing,
			GroupFile::new(self.directory),
		))
	}

	pub fn open_for_extension(
		self,
	) -> Result<Option<GroupStore<V, P>>, Unavailable> {
		Ok(read_push_key(&self.directory)?.map(|sealing| {
			GroupStore::new(
				self.vault,
				self.preferences,
				sealing,
				GroupFile::new(self.directory),
			)
		}))
	}

	fn start_over(&self) -> Result<SealingKey, String> {
		let file = GroupFile::new(self.directory.clone());
		erase_shared(&self.vault, &self.preferences, &file).map_err(|_| {
			"could not erase the push secrets of a previous install".to_owned()
		})?;
		let sealing =
			SealingKey::generate().ok_or("could not draw a push key")?;
		fs::create_dir_all(&self.directory)
			.and_then(|()| {
				replace_private(
					&self.directory.join(PUSH_KEY_FILE),
					sealing.as_bytes(),
				)
			})
			.map_err(|error| {
				format!("could not write the push key: {error}")
			})?;
		Ok(sealing)
	}
}

fn kept_aside(
	ledger: &Path,
	damaged: &Path,
	link: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
	match fs::remove_file(damaged) {
		Ok(()) => {}
		Err(error) if error.kind() == io::ErrorKind::NotFound => {}
		Err(error) => return Err(error),
	}
	if link(ledger, damaged).is_ok() {
		return Ok(());
	}
	let mut temp = damaged.as_os_str().to_owned();
	temp.push(".tmp");
	let temp = PathBuf::from(temp);
	fs::copy(ledger, &temp)
		.and_then(|_| File::open(&temp)?.sync_all())
		.and_then(|()| fs::rename(&temp, damaged))
		.inspect_err(|_| {
			fs::remove_file(&temp).ok();
		})
}

fn read_push_key(directory: &Path) -> Result<Option<SealingKey>, Unavailable> {
	match fs::read(directory.join(PUSH_KEY_FILE)) {
		Ok(bytes) => Ok(SealingKey::from_bytes(&bytes)),
		Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
		Err(_) => Err(Unavailable),
	}
}

fn replace_private(path: &Path, secret: &[u8]) -> io::Result<()> {
	let mut temp = path.as_os_str().to_owned();
	temp.push(format!(".{}.tmp", std::process::id()));
	let temp = PathBuf::from(temp);
	fs::OpenOptions::new()
		.write(true)
		.create_new(true)
		.mode(PRIVATE)
		.open(&temp)
		.and_then(|mut file| {
			readable_after_first_unlock(&file)?;
			file.write_all(secret)?;
			file.sync_all()
		})
		.and_then(|()| fs::rename(&temp, path))
		.inspect_err(|_| {
			fs::remove_file(&temp).ok();
		})
}

#[cfg(test)]
mod tests;

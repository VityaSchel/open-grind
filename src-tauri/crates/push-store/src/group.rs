use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::backends::{Preferences, Unavailable, Vault};
use crate::group_store::{erase_shared, GroupStore};
use crate::sealing::SealingKey;

pub const PUSH_KEY_DIRECTORY: &str = "Library/Application Support";
pub const PUSH_KEY_FILE: &str = "push.key";
pub const PUSH_LOCK_FILE: &str = "push.lock";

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
		Ok(GroupStore::new(self.vault, self.preferences, sealing))
	}

	pub fn open_for_extension(
		self,
	) -> Result<Option<GroupStore<V, P>>, Unavailable> {
		Ok(read_push_key(&self.directory)?.map(|sealing| {
			GroupStore::new(self.vault, self.preferences, sealing)
		}))
	}

	fn start_over(&self) -> Result<SealingKey, String> {
		erase_shared(&self.vault, &self.preferences).map_err(|_| {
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
		.mode(0o600)
		.open(&temp)
		.and_then(|mut file| {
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

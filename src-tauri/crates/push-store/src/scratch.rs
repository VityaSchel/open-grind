use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) struct Scratch(PathBuf);

impl Scratch {
	pub(crate) fn new() -> Scratch {
		static NEXT: AtomicU64 = AtomicU64::new(0);
		let path = std::env::temp_dir().join(format!(
			"push-store-table-{}-{}",
			std::process::id(),
			NEXT.fetch_add(1, Ordering::Relaxed)
		));
		fs::create_dir_all(&path).unwrap();
		Scratch(path)
	}

	pub(crate) fn path(&self) -> &Path {
		&self.0
	}
}

impl Default for Scratch {
	fn default() -> Scratch {
		Scratch::new()
	}
}

impl Drop for Scratch {
	fn drop(&mut self) {
		fs::remove_dir_all(&self.0).ok();
	}
}

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use objc2_foundation::{NSFileManager, NSURL};

use crate::app_language::native_strings_before_launch;
use crate::native_strings::NativeText;

const SHARED: &str = "/Applications";
const QUARANTINE: &str = "com.apple.quarantine";

pub fn enforce_home() {
	if cfg!(debug_assertions) {
		return;
	}
	let Ok(exe) = std::env::current_exe() else {
		return;
	};
	let Some(bundle) = super::enclosing_bundle(&exe) else {
		return;
	};
	if installed(&bundle) {
		return;
	}

	let strings = native_strings_before_launch();
	let move_label = strings.text(NativeText::LocationMove).to_owned();
	let quit_label = strings.text(NativeText::LocationQuit).to_owned();
	let answer = rfd::MessageDialog::new()
		.set_level(rfd::MessageLevel::Error)
		.set_title(strings.text(NativeText::LocationTitle))
		.set_description(
			strings
				.fill(NativeText::LocationDescription, &[("folder", SHARED)]),
		)
		.set_buttons(rfd::MessageButtons::OkCancelCustom(
			move_label.clone(),
			quit_label.clone(),
		))
		.show();
	if answer != rfd::MessageDialogResult::Custom(move_label) {
		std::process::exit(1);
	}

	let source = translocation::original(&bundle).unwrap_or(bundle.clone());
	match relocate(&bundle, &destinations()) {
		Ok(moved) => {
			let _ = trash(&source);
			super::bundle::open_after_exit(&moved);
			std::process::exit(0);
		}
		Err(_) => {
			let _ = Command::new("/usr/bin/open")
				.arg("-R")
				.arg(&source)
				.status();
			rfd::MessageDialog::new()
				.set_level(rfd::MessageLevel::Error)
				.set_title(strings.text(NativeText::LocationTitle))
				.set_description(strings.text(NativeText::LocationFailed))
				.set_buttons(rfd::MessageButtons::OkCustom(quit_label))
				.show();
			std::process::exit(1);
		}
	}
}

fn installed(bundle: &Path) -> bool {
	let Some(parent) = bundle.parent() else {
		return false;
	};
	parent == Path::new(SHARED) || Some(parent.to_path_buf()) == personal()
}

fn personal() -> Option<PathBuf> {
	std::env::var_os("HOME")
		.map(|home| PathBuf::from(home).join("Applications"))
}

fn destinations() -> Vec<PathBuf> {
	std::iter::once(PathBuf::from(SHARED))
		.chain(personal())
		.collect()
}

fn relocate(source: &Path, folders: &[PathBuf]) -> io::Result<PathBuf> {
	let name = source
		.file_name()
		.ok_or_else(|| io::Error::other("the app has no file name"))?;
	let mut failure = io::Error::other("no Applications folder to move into");
	for folder in folders {
		match place(source, folder, name) {
			Ok(placed) => return Ok(placed),
			Err(error) => failure = error,
		}
	}
	Err(failure)
}

fn place(source: &Path, folder: &Path, name: &OsStr) -> io::Result<PathBuf> {
	fs::create_dir_all(folder)?;
	let target = folder.join(name);
	let mut staging_name = OsStr::new(".").to_os_string();
	staging_name.push(name);
	staging_name.push(format!(".{}", std::process::id()));
	let staging = folder.join(staging_name);
	let _ = fs::remove_dir_all(&staging);

	let placed = copy_unquarantined(source, &staging).and_then(|()| {
		if target.exists() {
			super::bundle::swap(&staging, &target)?;
			let _ = fs::remove_dir_all(&staging);
			Ok(())
		} else {
			fs::rename(&staging, &target)
		}
	});
	if placed.is_err() {
		let _ = fs::remove_dir_all(&staging);
	}
	placed.map(|()| target)
}

// The user already opened this copy past Gatekeeper; a copy that keeps the
// quarantine would run translocated from a random read-only folder again.
fn copy_unquarantined(source: &Path, staging: &Path) -> io::Result<()> {
	let copied = Command::new("/usr/bin/ditto")
		.arg(source)
		.arg(staging)
		.status()?;
	if !copied.success() {
		return Err(io::Error::other("ditto could not copy the app"));
	}
	let _ = Command::new("/usr/bin/xattr")
		.args(["-d", "-r", QUARANTINE])
		.arg(staging)
		.status();
	Ok(())
}

fn trash(path: &Path) -> io::Result<()> {
	let url = NSURL::from_directory_path(path)
		.ok_or_else(|| io::Error::other("unusable path"))?;
	NSFileManager::defaultManager()
		.trashItemAtURL_resultingItemURL_error(&url, None)
		.map_err(|error| {
			io::Error::other(error.localizedDescription().to_string())
		})
}

#[cfg(feature = "private-api")]
mod translocation {
	use std::ffi::c_void;
	use std::path::{Path, PathBuf};
	use std::ptr;

	use objc2::rc::Retained;
	use objc2_foundation::NSURL;

	#[link(name = "Security", kind = "framework")]
	extern "C" {
		fn SecTranslocateIsTranslocatedURL(
			path: *const c_void,
			is_translocated: *mut bool,
			error: *mut *mut c_void,
		) -> bool;
		fn SecTranslocateCreateOriginalPathForURL(
			translocated_path: *const c_void,
			error: *mut *mut c_void,
		) -> *mut c_void;
	}

	pub fn original(running: &Path) -> Option<PathBuf> {
		let url = NSURL::from_directory_path(running)?;
		let url_ref = Retained::as_ptr(&url).cast::<c_void>();
		let mut translocated = false;
		let answered = unsafe {
			SecTranslocateIsTranslocatedURL(
				url_ref,
				&mut translocated,
				ptr::null_mut(),
			)
		};
		if !answered || !translocated {
			return None;
		}
		let original = unsafe {
			Retained::from_raw(
				SecTranslocateCreateOriginalPathForURL(
					url_ref,
					ptr::null_mut(),
				)
				.cast::<NSURL>(),
			)
		}?;
		original.to_file_path()
	}
}

#[cfg(not(feature = "private-api"))]
mod translocation {
	use std::path::{Path, PathBuf};

	pub fn original(_running: &Path) -> Option<PathBuf> {
		None
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn scratch(name: &str) -> PathBuf {
		let dir = std::env::temp_dir()
			.join(format!("og-location-{}-{name}", std::process::id()));
		let _ = fs::remove_dir_all(&dir);
		fs::create_dir_all(&dir).unwrap();
		dir
	}

	fn app(at: &Path, marker: &str) -> PathBuf {
		fs::create_dir_all(at.join("Contents")).unwrap();
		fs::write(at.join("Contents/marker"), marker).unwrap();
		at.to_path_buf()
	}

	fn marker(app: &Path) -> String {
		fs::read_to_string(app.join("Contents/marker")).unwrap()
	}

	fn names(folder: &Path) -> Vec<String> {
		let mut names: Vec<_> = fs::read_dir(folder)
			.unwrap()
			.map(|entry| entry.unwrap().file_name().to_string_lossy().into())
			.collect();
		names.sort();
		names
	}

	#[test]
	fn only_an_applications_folder_counts_as_installed() {
		assert!(installed(Path::new("/Applications/Open Grind.app")));
		assert!(!installed(Path::new("/Volumes/Open Grind/Open Grind.app")));
		assert!(!installed(Path::new("/Users/x/Downloads/Open Grind.app")));
		assert!(!installed(Path::new(
			"/Applications/Utilities/Open Grind.app"
		)));
	}

	#[test]
	fn the_per_user_applications_folder_counts_too() {
		let Some(personal) = personal() else {
			return;
		};
		assert!(installed(&personal.join("Open Grind.app")));
	}

	#[test]
	fn the_shared_folder_comes_first_and_the_personal_one_after_it() {
		let folders = destinations();
		assert_eq!(folders[0], Path::new("/Applications"));
		assert_eq!(folders.get(1), personal().as_ref());
	}

	#[test]
	fn the_app_is_copied_under_its_own_name_and_the_source_stays() {
		let dir = scratch("copy");
		let source = app(&dir.join("Downloads/Open Grind.app"), "new");
		let folder = dir.join("Applications");

		let placed = relocate(&source, std::slice::from_ref(&folder)).unwrap();

		assert_eq!(placed, folder.join("Open Grind.app"));
		assert_eq!(marker(&placed), "new");
		assert_eq!(marker(&source), "new");
		assert_eq!(names(&folder), ["Open Grind.app"]);
		let _ = fs::remove_dir_all(dir);
	}

	#[test]
	fn a_copy_already_in_the_folder_is_replaced() {
		let dir = scratch("replace");
		let source = app(&dir.join("Downloads/Open Grind.app"), "new");
		let folder = dir.join("Applications");
		app(&folder.join("Open Grind.app"), "old");

		let placed = relocate(&source, std::slice::from_ref(&folder)).unwrap();

		assert_eq!(marker(&placed), "new");
		assert_eq!(names(&folder), ["Open Grind.app"]);
		let _ = fs::remove_dir_all(dir);
	}

	#[test]
	fn a_folder_it_cannot_use_falls_back_to_the_next_one() {
		let dir = scratch("fallback");
		let source = app(&dir.join("Downloads/Open Grind.app"), "new");
		let blocked = dir.join("not-a-folder");
		fs::write(&blocked, b"").unwrap();
		let personal = dir.join("home/Applications");

		let placed =
			relocate(&source, &[blocked.clone(), personal.clone()]).unwrap();

		assert_eq!(placed, personal.join("Open Grind.app"));
		assert!(blocked.is_file());
		let _ = fs::remove_dir_all(dir);
	}

	#[test]
	fn the_copy_drops_the_quarantine_so_it_does_not_run_translocated() {
		let dir = scratch("quarantine");
		let source = app(&dir.join("Downloads/Open Grind.app"), "new");
		let tagged = Command::new("/usr/bin/xattr")
			.args(["-w", QUARANTINE, "0081;00000000;Test;"])
			.arg(&source)
			.status()
			.unwrap();
		assert!(tagged.success());

		let placed = relocate(&source, &[dir.join("Applications")]).unwrap();

		let listed = Command::new("/usr/bin/xattr")
			.arg(&placed)
			.output()
			.unwrap();
		assert!(!String::from_utf8_lossy(&listed.stdout).contains(QUARANTINE));
		let _ = fs::remove_dir_all(dir);
	}

	#[test]
	fn a_failed_copy_leaves_no_staging_folder_behind() {
		let dir = scratch("missing");
		let folder = dir.join("Applications");

		assert!(
			relocate(&dir.join("Gone.app"), std::slice::from_ref(&folder))
				.is_err()
		);

		assert!(names(&folder).is_empty());
		let _ = fs::remove_dir_all(dir);
	}

	#[test]
	fn a_path_outside_any_translocation_has_no_original() {
		assert_eq!(translocation::original(Path::new("/Applications")), None);
	}
}

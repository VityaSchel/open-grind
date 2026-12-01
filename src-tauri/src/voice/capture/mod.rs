#[cfg(target_os = "android")]
pub(crate) mod android;
#[cfg(any(target_os = "android", test))]
mod android_capture;
#[cfg(test)]
mod android_pins;
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(any(
	target_os = "linux",
	target_os = "dragonfly",
	target_os = "freebsd",
	target_os = "netbsd",
	target_os = "openbsd"
))]
mod linux;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(any(
	target_os = "windows",
	target_os = "linux",
	target_os = "dragonfly",
	target_os = "freebsd",
	target_os = "netbsd",
	target_os = "openbsd",
	test
))]
mod worker;

use std::any::Any;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use tauri::AppHandle;
use zeroize::Zeroize;

pub const SAMPLE_RATE: u32 = 16_000;

#[cfg_attr(
	any(
		target_os = "ios",
		target_os = "macos",
		target_os = "linux",
		target_os = "dragonfly",
		target_os = "freebsd",
		target_os = "netbsd",
		target_os = "openbsd"
	),
	allow(dead_code)
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
	Granted,
	JustGranted,
	Declined,
	Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
	NoMicrophone,
	Blocked,
	Muted,
	Busy,
	#[cfg_attr(
		any(
			target_os = "windows",
			target_os = "linux",
			target_os = "dragonfly",
			target_os = "freebsd",
			target_os = "netbsd",
			target_os = "openbsd"
		),
		allow(dead_code)
	)]
	Hidden,
	Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureFailure {
	DeviceLost,
	Interrupted,
	Silenced,
	Hidden,
	Failed(String),
}

pub trait PcmReceiver: Send + Sync + 'static {
	fn receive(&self, pcm: &[i16]) -> bool;
	fn fail(&self, failure: CaptureFailure);
	fn wanted(&self) -> bool;
}

#[derive(Clone)]
pub struct Lease {
	_turn: Arc<dyn Any + Send + Sync>,
}

impl Lease {
	fn of(turn: impl Send + Sync + 'static) -> Self {
		Self {
			_turn: Arc::new(turn),
		}
	}
}

#[derive(Clone)]
pub struct PcmSink {
	receiver: Arc<dyn PcmReceiver>,
	lease: Lease,
}

impl PcmSink {
	pub fn new(receiver: Arc<dyn PcmReceiver>) -> Self {
		Self {
			receiver,
			lease: Lease::of(()),
		}
	}

	pub fn holding(self, turn: impl Send + Sync + 'static) -> Self {
		Self {
			lease: Lease::of(turn),
			..self
		}
	}

	pub fn lease(&self) -> Lease {
		self.lease.clone()
	}

	pub fn wanted(&self) -> bool {
		self.receiver.wanted()
	}

	pub fn hand_over(&self, pcm: &mut [i16]) -> bool {
		let wanted = self.receiver.receive(pcm);
		pcm.zeroize();
		wanted
	}

	pub fn fail(&self, failure: CaptureFailure) {
		self.receiver.fail(failure);
	}

	#[cfg(test)]
	pub fn without_lease(&self) -> Self {
		Self::new(self.receiver.clone())
	}
}

pub trait OpenMicrophone: Send {
	fn close(self: Box<Self>);
}

pub type AccessRequest<'a> =
	Pin<Box<dyn Future<Output = Result<Access, OpenError>> + Send + 'a>>;

pub trait Microphone: Send + Sync + 'static {
	fn request_access(&self) -> AccessRequest<'_>;

	fn open(&self, sink: PcmSink)
		-> Result<Box<dyn OpenMicrophone>, OpenError>;
}

#[cfg(target_os = "android")]
pub fn microphone(app: &AppHandle) -> Arc<dyn Microphone> {
	Arc::new(android::AndroidMicrophone::new(app.clone()))
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub fn microphone(app: &AppHandle) -> Arc<dyn Microphone> {
	Arc::new(apple::AppleMicrophone::new(app.clone()))
}

#[cfg(target_os = "windows")]
pub fn microphone(_app: &AppHandle) -> Arc<dyn Microphone> {
	Arc::new(windows::WindowsMicrophone::new())
}

#[cfg(any(
	target_os = "linux",
	target_os = "dragonfly",
	target_os = "freebsd",
	target_os = "netbsd",
	target_os = "openbsd"
))]
pub fn microphone(_app: &AppHandle) -> Arc<dyn Microphone> {
	Arc::new(linux::LinuxMicrophone::new())
}

#[cfg(test)]
mod tests {
	use std::sync::Mutex;

	use super::*;

	#[derive(Default)]
	struct Collected(Mutex<Vec<i16>>);

	impl PcmReceiver for Collected {
		fn receive(&self, pcm: &[i16]) -> bool {
			self.0.lock().expect("samples").extend_from_slice(pcm);
			true
		}

		fn fail(&self, _failure: CaptureFailure) {}

		fn wanted(&self) -> bool {
			true
		}
	}

	#[test]
	fn samples_are_wiped_from_the_device_buffer_once_handed_over() {
		let collected = Arc::new(Collected::default());
		let sink = PcmSink::new(collected.clone());
		let mut buffer = [7_i16, -7, 1];

		assert!(sink.hand_over(&mut buffer));

		assert_eq!(buffer, [0, 0, 0]);
		assert_eq!(*collected.0.lock().expect("samples"), [7, -7, 1]);
	}
}

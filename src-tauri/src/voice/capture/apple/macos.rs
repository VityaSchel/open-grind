use std::ffi::c_void;
use std::ptr::{null, null_mut, without_provenance_mut, NonNull};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};

use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_audio_toolbox::{
	kAudioQueueProperty_CurrentDevice, AudioQueueSetProperty,
};
use objc2_av_foundation::{
	AVAuthorizationStatus, AVCaptureDevice, AVMediaType, AVMediaTypeAudio,
};
use objc2_core_audio::{
	kAudioDevicePermissionsError as DEVICE_IS_HOGGED,
	kAudioDevicePropertyDeviceIsAlive, kAudioDevicePropertyDeviceUID,
	kAudioDevicePropertyMute, kAudioDevicePropertyVolumeScalar,
	kAudioHardwareBadDeviceError as BAD_DEVICE,
	kAudioHardwareBadObjectError as BAD_OBJECT,
	kAudioHardwarePropertyDefaultInputDevice, kAudioObjectPropertyElementMain,
	kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyScopeInput,
	kAudioObjectSystemObject, kAudioObjectUnknown,
	AudioObjectAddPropertyListener, AudioObjectGetPropertyData,
	AudioObjectHasProperty, AudioObjectID, AudioObjectPropertyAddress,
	AudioObjectPropertyScope, AudioObjectPropertySelector,
	AudioObjectRemovePropertyListener,
};
use objc2_core_foundation::{CFRetained, CFString};
use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
use tauri::{AppHandle, Runtime};
use tokio::sync::oneshot;

use super::feed::{lock, refusal_after, Feed};
use super::queue::{check, Queue, Status};
use super::{answered, prompt, record};
use crate::voice::capture::{
	Access, AccessRequest, CaptureFailure, Microphone, OpenError,
	OpenMicrophone, PcmSink,
};

const SYSTEM: AudioObjectID = kAudioObjectSystemObject as AudioObjectID;

pub struct AppleMicrophone;

impl AppleMicrophone {
	pub fn new<R: Runtime>(_app: AppHandle<R>) -> Self {
		Self
	}
}

impl Microphone for AppleMicrophone {
	fn request_access(&self) -> AccessRequest<'_> {
		Box::pin(async {
			usable(default_input().ok_or(OpenError::NoMicrophone)?)?;
			let media = audio_media()?;
			match standing(authorization(media)) {
				Some(access) => Ok(access),
				None => Ok(answered(ask(media)).await),
			}
		})
	}

	fn open(
		&self,
		sink: PcmSink,
	) -> Result<Box<dyn OpenMicrophone>, OpenError> {
		record(Feed::new(sink), AwakeDisplay::keep(), |feed| {
			let device = default_input().ok_or(OpenError::NoMicrophone)?;
			let uid = uid(device).ok_or(OpenError::NoMicrophone)?;
			if standing(authorization(audio_media()?)) != Some(Access::Granted)
			{
				return Err(OpenError::Blocked);
			}
			let watch = Watch::start(device, feed)?;
			let queue = Queue::new(feed)?;
			pin(&queue, &uid)?;
			queue.start()?;
			Ok((watch, queue))
		})
	}
}

struct AwakeDisplay(Retained<ProtocolObject<dyn NSObjectProtocol>>);

unsafe impl Send for AwakeDisplay {}

impl AwakeDisplay {
	fn keep() -> Self {
		let reason = NSString::from_str("Recording a voice message");
		Self(
			NSProcessInfo::processInfo().beginActivityWithOptions_reason(
				NSActivityOptions::IdleDisplaySleepDisabled,
				&reason,
			),
		)
	}
}

impl Drop for AwakeDisplay {
	fn drop(&mut self) {
		unsafe { NSProcessInfo::processInfo().endActivity(&self.0) };
	}
}

fn audio_media() -> Result<&'static AVMediaType, OpenError> {
	unsafe { AVMediaTypeAudio }.ok_or_else(|| {
		OpenError::Failed("AVFoundation has no audio media type".into())
	})
}

fn authorization(media: &AVMediaType) -> AVAuthorizationStatus {
	unsafe { AVCaptureDevice::authorizationStatusForMediaType(media) }
}

fn standing(status: AVAuthorizationStatus) -> Option<Access> {
	match status {
		AVAuthorizationStatus::NotDetermined => None,
		AVAuthorizationStatus::Authorized => Some(Access::Granted),
		_ => Some(Access::Blocked),
	}
}

fn ask(media: &AVMediaType) -> oneshot::Receiver<bool> {
	let (completion, answer) = prompt();
	unsafe {
		AVCaptureDevice::requestAccessForMediaType_completionHandler(
			media,
			&completion,
		);
	}
	answer
}

fn pin(queue: &Queue, uid: &CFString) -> Result<(), OpenError> {
	let uid: *const CFString = uid;
	check("AudioQueueSetProperty", unsafe {
		AudioQueueSetProperty(
			queue.raw(),
			kAudioQueueProperty_CurrentDevice,
			NonNull::from(&uid).cast(),
			size_of::<*const CFString>() as u32,
		)
	})
}

const fn address(
	selector: AudioObjectPropertySelector,
	scope: AudioObjectPropertyScope,
) -> AudioObjectPropertyAddress {
	AudioObjectPropertyAddress {
		mSelector: selector,
		mScope: scope,
		mElement: kAudioObjectPropertyElementMain,
	}
}

const DEFAULT_INPUT: AudioObjectPropertyAddress = address(
	kAudioHardwarePropertyDefaultInputDevice,
	kAudioObjectPropertyScopeGlobal,
);
const UID: AudioObjectPropertyAddress = address(
	kAudioDevicePropertyDeviceUID,
	kAudioObjectPropertyScopeGlobal,
);
const ALIVE: AudioObjectPropertyAddress = address(
	kAudioDevicePropertyDeviceIsAlive,
	kAudioObjectPropertyScopeGlobal,
);
const MUTE: AudioObjectPropertyAddress =
	address(kAudioDevicePropertyMute, kAudioObjectPropertyScopeInput);
const VOLUME: AudioObjectPropertyAddress = address(
	kAudioDevicePropertyVolumeScalar,
	kAudioObjectPropertyScopeInput,
);

const WATCHED: [AudioObjectPropertyAddress; 3] = [ALIVE, MUTE, VOLUME];

fn has(object: AudioObjectID, address: &AudioObjectPropertyAddress) -> bool {
	unsafe { AudioObjectHasProperty(object, NonNull::from(address)) }
}

fn property<T: Copy>(
	object: AudioObjectID,
	address: &AudioObjectPropertyAddress,
	mut value: T,
) -> Option<T> {
	let expected = size_of::<T>() as u32;
	let mut size = expected;
	let status = unsafe {
		AudioObjectGetPropertyData(
			object,
			NonNull::from(address),
			0,
			null(),
			NonNull::from(&mut size),
			NonNull::from(&mut value).cast(),
		)
	};
	(status == 0 && size == expected).then_some(value)
}

fn default_input() -> Option<AudioObjectID> {
	property(SYSTEM, &DEFAULT_INPUT, kAudioObjectUnknown)
		.filter(|device| *device != kAudioObjectUnknown)
}

fn uid(device: AudioObjectID) -> Option<CFRetained<CFString>> {
	let uid = property(device, &UID, null_mut::<CFString>())?;
	NonNull::new(uid).map(|uid| unsafe { CFRetained::from_raw(uid) })
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Condition {
	alive: bool,
	muted: Option<u32>,
	volume: Option<f32>,
}

impl Condition {
	fn of(device: AudioObjectID) -> Self {
		Self {
			alive: property(device, &ALIVE, 0_u32)
				.is_some_and(|alive| alive != 0),
			muted: property(device, &MUTE, 0_u32),
			volume: property(device, &VOLUME, 1_f32),
		}
	}

	fn trouble(self) -> Option<CaptureFailure> {
		if !self.alive {
			return Some(CaptureFailure::DeviceLost);
		}
		let silent = self.muted.is_some_and(|muted| muted != 0)
			|| self.volume.is_some_and(|volume| volume <= 0.0);
		silent.then_some(CaptureFailure::Silenced)
	}
}

fn usable(device: AudioObjectID) -> Result<(), OpenError> {
	match Condition::of(device).trouble() {
		Some(trouble) => Err(refusal_after(&trouble)),
		None => Ok(()),
	}
}

static WATCHERS: Mutex<Vec<(usize, Weak<Feed>)>> = Mutex::new(Vec::new());
static NEXT_TICKET: AtomicUsize = AtomicUsize::new(1);

struct Watch {
	device: AudioObjectID,
	ticket: usize,
}

impl Watch {
	fn start(
		device: AudioObjectID,
		feed: &Arc<Feed>,
	) -> Result<Self, OpenError> {
		let ticket = NEXT_TICKET.fetch_add(1, Ordering::Relaxed);
		lock(&WATCHERS).push((ticket, Arc::downgrade(feed)));
		let watch = Self { device, ticket };
		for address in WATCHED.iter().filter(|address| has(device, address)) {
			check("AudioObjectAddPropertyListener", unsafe {
				AudioObjectAddPropertyListener(
					device,
					NonNull::from(address),
					Some(on_device_changed),
					without_provenance_mut(ticket),
				)
			})?;
		}
		usable(device)?;
		Ok(watch)
	}
}

impl Drop for Watch {
	fn drop(&mut self) {
		lock(&WATCHERS).retain(|(ticket, _)| *ticket != self.ticket);
		for address in &WATCHED {
			unsafe {
				AudioObjectRemovePropertyListener(
					self.device,
					NonNull::from(address),
					Some(on_device_changed),
					without_provenance_mut(self.ticket),
				);
			}
		}
	}
}

fn watcher(ticket: usize) -> Option<Arc<Feed>> {
	lock(&WATCHERS)
		.iter()
		.find(|(watcher, _)| *watcher == ticket)
		.and_then(|(_, feed)| feed.upgrade())
}

unsafe extern "C-unwind" fn on_device_changed(
	device: AudioObjectID,
	_count: u32,
	_addresses: NonNull<AudioObjectPropertyAddress>,
	ticket: *mut c_void,
) -> Status {
	report(ticket.addr(), Condition::of(device));
	0
}

fn report(ticket: usize, condition: Condition) {
	if let (Some(feed), Some(trouble)) = (watcher(ticket), condition.trouble())
	{
		feed.fail(trouble);
	}
}

pub fn stopped_by_itself() -> CaptureFailure {
	CaptureFailure::DeviceLost
}

pub fn refusal_of(status: Status) -> Option<OpenError> {
	match status {
		BAD_DEVICE | BAD_OBJECT => Some(OpenError::NoMicrophone),
		DEVICE_IS_HOGGED => Some(OpenError::Busy),
		_ => None,
	}
}

#[cfg(test)]
#[path = "macos_tests.rs"]
mod tests;

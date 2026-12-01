use std::ffi::c_void;
use std::ptr::{null, null_mut, NonNull};
use std::slice;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use objc2_audio_toolbox::{
	kAudioQueueErr_CannotStartYet as CANNOT_START_YET,
	kAudioQueueErr_EnqueueDuringReset as ENQUEUE_DURING_RESET,
	kAudioQueueErr_InvalidDevice as INVALID_DEVICE,
	kAudioQueueErr_Permissions as PERMISSIONS, kAudioQueueProperty_IsRunning,
	AudioQueueAddPropertyListener, AudioQueueAllocateBuffer, AudioQueueBuffer,
	AudioQueueBufferRef, AudioQueueDispose, AudioQueueEnqueueBuffer,
	AudioQueueGetProperty, AudioQueueNewInput, AudioQueuePropertyID,
	AudioQueueRef, AudioQueueRemovePropertyListener, AudioQueueStart,
	AudioQueueStop,
};
use objc2_core_audio_types::{
	kAudioFormatFlagIsPacked, kAudioFormatFlagIsSignedInteger,
	kAudioFormatLinearPCM, AudioStreamBasicDescription,
	AudioStreamPacketDescription, AudioTimeStamp,
};
use zeroize::Zeroize;

use super::feed::Feed;
use super::system;
use crate::voice::capture::{CaptureFailure, OpenError, SAMPLE_RATE};

pub type Status = i32;

const BUFFERS: usize = 8;
const BUFFER_MILLIS: u32 = 20;
const SAMPLE_BYTES: u32 = i16::BITS / u8::BITS;
const START_RETRY: Duration = Duration::from_millis(50);

pub struct Queue {
	raw: AudioQueueRef,
	buffers: [AudioQueueBufferRef; BUFFERS],
	feed: Arc<Feed>,
	context: *const Feed,
}

impl Queue {
	pub fn new(feed: &Arc<Feed>) -> Result<Self, OpenError> {
		let format = mono_pcm16();
		let context = Arc::into_raw(Arc::clone(feed));
		let mut raw = null_mut();
		let status = unsafe {
			AudioQueueNewInput(
				NonNull::from(&format),
				Some(on_input),
				context.cast_mut().cast(),
				None,
				None,
				0,
				NonNull::from(&mut raw),
			)
		};
		if status != 0 || raw.is_null() {
			drop(unsafe { Arc::from_raw(context) });
			return Err(refusal("AudioQueueNewInput", status));
		}
		let mut queue = Self {
			raw,
			buffers: [null_mut(); BUFFERS],
			feed: Arc::clone(feed),
			context,
		};
		queue.fill_up()?;
		queue.watch_for_a_stop()?;
		Ok(queue)
	}

	pub fn start(&self) -> Result<(), OpenError> {
		start_once_settled(
			|| self.feed.still_wanted(),
			|| unsafe { AudioQueueStart(self.raw, null()) },
		)
	}

	fn watch_for_a_stop(&self) -> Result<(), OpenError> {
		check("AudioQueueAddPropertyListener", unsafe {
			AudioQueueAddPropertyListener(
				self.raw,
				kAudioQueueProperty_IsRunning,
				Some(on_running_changed),
				self.context.cast_mut().cast(),
			)
		})
	}

	fn fill_up(&mut self) -> Result<(), OpenError> {
		for buffer in &mut self.buffers {
			check("AudioQueueAllocateBuffer", unsafe {
				AudioQueueAllocateBuffer(
					self.raw,
					buffer_bytes(SAMPLE_RATE, BUFFER_MILLIS),
					NonNull::from(&mut *buffer),
				)
			})?;
			check("AudioQueueEnqueueBuffer", unsafe {
				AudioQueueEnqueueBuffer(self.raw, *buffer, 0, null())
			})?;
		}
		Ok(())
	}

	fn wipe(&self) {
		self.feed.without_callbacks(|| {
			for buffer in self.buffers {
				if let Some(buffer) = NonNull::new(buffer) {
					unsafe { storage(buffer) }.zeroize();
				}
			}
		});
	}
}

#[cfg(target_os = "macos")]
impl Queue {
	pub fn raw(&self) -> AudioQueueRef {
		self.raw
	}
}

impl Drop for Queue {
	fn drop(&mut self) {
		self.feed.ignore();
		let disposed = unsafe {
			AudioQueueRemovePropertyListener(
				self.raw,
				kAudioQueueProperty_IsRunning,
				Some(on_running_changed),
				self.context.cast_mut().cast(),
			);
			AudioQueueStop(self.raw, true);
			self.wipe();
			AudioQueueDispose(self.raw, true)
		};
		if disposed == 0 {
			drop(unsafe { Arc::from_raw(self.context) });
		} else {
			tracing::warn!(
				"[voice] AudioQueueDispose failed with {}",
				spell(disposed)
			);
		}
	}
}

unsafe extern "C-unwind" fn on_input(
	context: *mut c_void,
	queue: AudioQueueRef,
	buffer: AudioQueueBufferRef,
	_start: NonNull<AudioTimeStamp>,
	_packets: u32,
	_descriptions: *const AudioStreamPacketDescription,
) {
	let (Some(context), Some(filled)) =
		(NonNull::new(context.cast::<Feed>()), NonNull::new(buffer))
	else {
		return;
	};
	let feed = unsafe { context.as_ref() };
	if !feed.accept(|| unsafe { samples(filled) }) {
		return;
	}
	let status = unsafe { AudioQueueEnqueueBuffer(queue, buffer, 0, null()) };
	if status != 0 && feed.wanted() {
		feed.fail(failure("AudioQueueEnqueueBuffer", status));
	}
}

unsafe extern "C-unwind" fn on_running_changed(
	context: *mut c_void,
	queue: AudioQueueRef,
	property: AudioQueuePropertyID,
) {
	let Some(context) = NonNull::new(context.cast::<Feed>()) else {
		return;
	};
	let feed = unsafe { context.as_ref() };
	let mut running = 0_u32;
	let mut size = SIZE_OF_U32;
	let status = unsafe {
		AudioQueueGetProperty(
			queue,
			property,
			NonNull::from(&mut running).cast(),
			NonNull::from(&mut size),
		)
	};
	if status == 0 && running == 0 {
		report_stopped(feed);
	}
}

fn report_stopped(feed: &Feed) {
	if feed.is_live() {
		feed.fail(system::stopped_by_itself());
	}
}

fn start_once_settled(
	still_wanted: impl Fn() -> Result<(), OpenError>,
	mut start: impl FnMut() -> Status,
) -> Result<(), OpenError> {
	loop {
		still_wanted()?;
		match start() {
			CANNOT_START_YET => thread::sleep(START_RETRY),
			status => return check("AudioQueueStart", status),
		}
	}
}

const SIZE_OF_U32: u32 = u32::BITS / u8::BITS;

unsafe fn storage<'queue>(
	buffer: NonNull<AudioQueueBuffer>,
) -> &'queue mut [u8] {
	unsafe {
		let buffer = buffer.as_ref();
		slice::from_raw_parts_mut(
			buffer.mAudioData.as_ptr().cast(),
			buffer.mAudioDataBytesCapacity as usize,
		)
	}
}

unsafe fn samples<'queue>(
	buffer: NonNull<AudioQueueBuffer>,
) -> &'queue mut [i16] {
	unsafe {
		let filled = buffer.as_ref().mAudioDataByteSize as usize;
		let storage = storage(buffer);
		let filled = filled.min(storage.len());
		storage[..filled].align_to_mut::<i16>().1
	}
}

fn mono_pcm16() -> AudioStreamBasicDescription {
	AudioStreamBasicDescription {
		mSampleRate: f64::from(SAMPLE_RATE),
		mFormatID: kAudioFormatLinearPCM,
		mFormatFlags: kAudioFormatFlagIsSignedInteger
			| kAudioFormatFlagIsPacked,
		mBytesPerPacket: SAMPLE_BYTES,
		mFramesPerPacket: 1,
		mBytesPerFrame: SAMPLE_BYTES,
		mChannelsPerFrame: 1,
		mBitsPerChannel: i16::BITS,
		mReserved: 0,
	}
}

const fn buffer_bytes(sample_rate: u32, millis: u32) -> u32 {
	sample_rate * millis / 1000 * SAMPLE_BYTES
}

pub fn check(step: &str, status: Status) -> Result<(), OpenError> {
	match status {
		0 => Ok(()),
		status => Err(refusal(step, status)),
	}
}

pub fn refusal(step: &str, status: Status) -> OpenError {
	match status {
		INVALID_DEVICE => OpenError::NoMicrophone,
		PERMISSIONS => OpenError::Blocked,
		status => system::refusal_of(status).unwrap_or_else(|| {
			OpenError::Failed(format!("{step} failed with {}", spell(status)))
		}),
	}
}

fn failure(step: &str, status: Status) -> CaptureFailure {
	if status == ENQUEUE_DURING_RESET {
		return system::stopped_by_itself();
	}
	match refusal(step, status) {
		OpenError::NoMicrophone => CaptureFailure::DeviceLost,
		OpenError::Busy => CaptureFailure::Interrupted,
		OpenError::Blocked | OpenError::Muted => CaptureFailure::Silenced,
		OpenError::Hidden => CaptureFailure::Hidden,
		OpenError::Failed(reason) => CaptureFailure::Failed(reason),
	}
}

pub fn spell(status: Status) -> String {
	let letters = status.to_be_bytes();
	match std::str::from_utf8(&letters) {
		Ok(word) if letters.iter().all(u8::is_ascii_graphic) => {
			format!("{word} ({status})")
		}
		Ok(_) | Err(_) => status.to_string(),
	}
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;

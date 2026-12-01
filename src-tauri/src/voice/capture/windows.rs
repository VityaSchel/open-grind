use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr;
use std::slice;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use windows::core::{h, Error, Result, HRESULT, PCWSTR};
use windows::Security::Authorization::AppCapabilityAccess::{
	AppCapability, AppCapabilityAccessStatus,
};
use windows::Win32::Foundation::{
	ERROR_NOT_FOUND, E_ACCESSDENIED, HANDLE, WAIT_EVENT, WAIT_OBJECT_0,
	WAIT_TIMEOUT,
};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
	eCapture, eConsole, IAudioCaptureClient, IAudioClient, IMMDevice,
	IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT,
	AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_DEVICE_IN_USE,
	AUDCLNT_E_ENDPOINT_CREATE_FAILED, AUDCLNT_E_EXCLUSIVE_MODE_ONLY,
	AUDCLNT_E_RESOURCES_INVALIDATED, AUDCLNT_SHAREMODE_SHARED,
	AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
	AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX, WAVE_FORMAT_PCM,
};
use windows::Win32::System::Com::{
	CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL,
	COINIT_MULTITHREADED,
};
use windows::Win32::System::Memory::{
	VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_READWRITE,
};
use windows::Win32::System::Threading::{
	CreateEventW, SetEvent, WaitForMultipleObjects,
};
use zeroize::{Zeroize, Zeroizing};

use super::worker::{CaptureThread, Watch, Worker};
use super::{
	Access, AccessRequest, CaptureFailure, Microphone, OpenError,
	OpenMicrophone, PcmSink, SAMPLE_RATE,
};

const FIRST_BUFFER_TIMEOUT: Duration = Duration::from_secs(3);
const SILENCE_TIMEOUT: Duration = Duration::from_secs(2);
const MUTE_RECHECK: Duration = Duration::from_millis(500);
const POLL_MILLISECONDS: u32 = 500;
const BUFFER_HUNDRED_NANOSECONDS: i64 = 2_000_000;
const BYTES_PER_SAMPLE: usize = size_of::<i16>();
const CHUNK_SAMPLES: usize = 2048;
const MOST_UNREAD_PACKETS: usize = 256;
const MICROPHONE_MISSING: HRESULT = HRESULT::from_win32(ERROR_NOT_FOUND.0);
const STOPPED: WAIT_EVENT = WAIT_OBJECT_0;
const READY: WAIT_EVENT = WAIT_EVENT(WAIT_OBJECT_0.0 + 1);

#[derive(Debug)]
enum Trouble {
	System(Error),
	Prompted,
	Muted,
	TimedOut,
}

impl From<Error> for Trouble {
	fn from(error: Error) -> Self {
		Self::System(error)
	}
}

impl From<Trouble> for OpenError {
	fn from(trouble: Trouble) -> Self {
		match trouble {
			Trouble::System(error) => match error.code() {
				code if is_lost(code) => Self::NoMicrophone,
				E_ACCESSDENIED => Self::Blocked,
				code if is_taken(code) => Self::Busy,
				_ => Self::Failed(error.to_string()),
			},
			Trouble::Muted => Self::Muted,
			Trouble::Prompted => {
				Self::Failed("Windows asked for microphone access".to_owned())
			}
			Trouble::TimedOut => {
				Self::Failed("the microphone sent no sound".to_owned())
			}
		}
	}
}

impl From<Trouble> for CaptureFailure {
	fn from(trouble: Trouble) -> Self {
		match trouble {
			Trouble::System(error) => match error.code() {
				code if is_lost(code) => Self::DeviceLost,
				E_ACCESSDENIED => Self::Silenced,
				code if is_taken(code) => Self::Interrupted,
				_ => Self::Failed(error.to_string()),
			},
			Trouble::Muted | Trouble::Prompted => Self::Silenced,
			Trouble::TimedOut => Self::DeviceLost,
		}
	}
}

fn is_lost(code: HRESULT) -> bool {
	[
		MICROPHONE_MISSING,
		AUDCLNT_E_DEVICE_INVALIDATED,
		AUDCLNT_E_RESOURCES_INVALIDATED,
		AUDCLNT_E_ENDPOINT_CREATE_FAILED,
	]
	.contains(&code)
}

fn is_taken(code: HRESULT) -> bool {
	[AUDCLNT_E_DEVICE_IN_USE, AUDCLNT_E_EXCLUSIVE_MODE_ONLY].contains(&code)
}

#[derive(Default)]
pub struct WindowsMicrophone;

impl WindowsMicrophone {
	pub fn new() -> Self {
		Self
	}
}

impl Microphone for WindowsMicrophone {
	fn request_access(&self) -> AccessRequest<'_> {
		Box::pin(async {
			let (answer, answered) = tokio::sync::oneshot::channel();
			thread::Builder::new()
				.name("voice-access".to_owned())
				.spawn(move || {
					let _ = answer.send(check_access());
				})
				.map_err(|error| OpenError::Failed(error.to_string()))?;
			answered.await.unwrap_or_else(|_| {
				Err(OpenError::Failed("the access check stopped".to_owned()))
			})
		})
	}

	fn open(
		&self,
		sink: PcmSink,
	) -> std::result::Result<Box<dyn OpenMicrophone>, OpenError> {
		let stop = Arc::new(
			Event::new(Reset::Manual)
				.map_err(|error| OpenError::Failed(error.to_string()))?,
		);
		let stopping = stop.clone();
		let microphone = CaptureThread::start(
			FIRST_BUFFER_TIMEOUT,
			sink,
			move || stopping.signal(),
			move |worker| capture(worker, &stop),
		)?;
		Ok(Box::new(microphone))
	}
}

fn check_access() -> std::result::Result<Access, OpenError> {
	let _apartment = Apartment::enter().map_err(Trouble::from)?;
	let device = usable_microphone()?;
	let (client, prompted) = prepare(&device);
	access_given(client.map(drop), prompted)
}

fn access_given(
	outcome: Result<()>,
	prompted: bool,
) -> std::result::Result<Access, OpenError> {
	match outcome {
		Ok(()) if prompted => Ok(Access::JustGranted),
		Ok(()) => Ok(Access::Granted),
		Err(error) if error.code() == E_ACCESSDENIED => Ok(if prompted {
			Access::Declined
		} else {
			Access::Blocked
		}),
		Err(error) => Err(Trouble::from(error).into()),
	}
}

fn capture(
	worker: &mut Worker,
	stop: &Event,
) -> std::result::Result<(), Trouble> {
	let _apartment = Apartment::enter()?;
	let device = usable_microphone()?;
	let (client, prompted) = prepare(&device);
	let client = client?;
	if prompted {
		return Err(Trouble::Prompted);
	}
	let ready = Event::new(Reset::Automatic)?;
	unsafe { client.SetEventHandle(ready.handle())? };
	let packets = unsafe { client.GetService()? };
	let signals = [stop.handle(), ready.handle()];
	record(worker, client, packets, signals, || is_muted(&device))
}

fn record(
	worker: &mut Worker,
	client: IAudioClient,
	packets: IAudioCaptureClient,
	signals: [HANDLE; 2],
	is_muted: impl Fn() -> bool,
) -> std::result::Result<(), Trouble> {
	if !worker.wanted() {
		return Ok(());
	}
	let stream = Stream::start(client, packets)?;
	read(worker, &stream.packets, signals, is_muted)
}

fn read(
	worker: &mut Worker,
	packets: &IAudioCaptureClient,
	signals: [HANDLE; 2],
	is_muted: impl Fn() -> bool,
) -> std::result::Result<(), Trouble> {
	let mut chunk = Zeroizing::new(vec![0; CHUNK_SAMPLES]);
	let mut watch = Watch::new(SILENCE_TIMEOUT, MUTE_RECHECK);
	loop {
		match unsafe {
			WaitForMultipleObjects(&signals, false, POLL_MILLISECONDS)
		} {
			STOPPED => return Ok(()),
			READY | WAIT_TIMEOUT => {}
			_ => return Err(Error::from_win32().into()),
		}
		while let Some(packet) = Packet::next(packets)? {
			watch.heard();
			if !packet.deliver(worker, &mut chunk) {
				return Ok(());
			}
		}
		if watch.recheck_is_due() && is_muted() {
			return Err(Trouble::Muted);
		}
		if watch.has_fallen_silent() {
			return Err(Trouble::TimedOut);
		}
	}
}

fn usable_microphone() -> std::result::Result<IMMDevice, Trouble> {
	let device = unsafe {
		let devices: IMMDeviceEnumerator =
			CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
		devices.GetDefaultAudioEndpoint(eCapture, eConsole)?
	};
	if is_muted(&device) {
		return Err(Trouble::Muted);
	}
	Ok(device)
}

fn is_muted(device: &IMMDevice) -> bool {
	let controls =
		unsafe { device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) };
	controls.is_ok_and(|controls| is_silenced(&controls))
}

fn is_silenced(controls: &IAudioEndpointVolume) -> bool {
	let (muted, level) =
		unsafe { (controls.GetMute(), controls.GetMasterVolumeLevelScalar()) };
	muted.is_ok_and(|muted| muted.as_bool())
		|| level.is_ok_and(|level| level <= 0.0)
}

fn prepare(device: &IMMDevice) -> (Result<IAudioClient>, bool) {
	watching_for_a_prompt(prompt_is_required, || initialize(device))
}

fn watching_for_a_prompt<T>(
	prompt_is_required: impl Fn() -> bool,
	open: impl FnOnce() -> Result<T>,
) -> (Result<T>, bool) {
	let required = prompt_is_required();
	let opened = open();
	let opened_unasked = opened.is_ok() && prompt_is_required();
	(opened, required && !opened_unasked)
}

fn prompt_is_required() -> bool {
	let status = AppCapability::Create(h!("microphone"))
		.and_then(|microphone| microphone.CheckAccess());
	status == Ok(AppCapabilityAccessStatus::UserPromptRequired)
}

fn initialize(device: &IMMDevice) -> Result<IAudioClient> {
	let format = WAVEFORMATEX {
		wFormatTag: WAVE_FORMAT_PCM as u16,
		nChannels: 1,
		nSamplesPerSec: SAMPLE_RATE,
		nAvgBytesPerSec: SAMPLE_RATE * BYTES_PER_SAMPLE as u32,
		nBlockAlign: BYTES_PER_SAMPLE as u16,
		wBitsPerSample: i16::BITS as u16,
		cbSize: 0,
	};
	unsafe {
		let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
		client.Initialize(
			AUDCLNT_SHAREMODE_SHARED,
			AUDCLNT_STREAMFLAGS_EVENTCALLBACK
				| AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
				| AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
			BUFFER_HUNDRED_NANOSECONDS,
			0,
			&format,
			None,
		)?;
		Ok(client)
	}
}

struct Apartment;

impl Apartment {
	fn enter() -> Result<Self> {
		unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
		Ok(Self)
	}
}

impl Drop for Apartment {
	fn drop(&mut self) {
		unsafe { CoUninitialize() };
	}
}

enum Reset {
	Manual,
	Automatic,
}

struct Event(OwnedHandle);

impl Event {
	fn new(reset: Reset) -> Result<Self> {
		let manual = matches!(reset, Reset::Manual);
		unsafe {
			let event = CreateEventW(None, manual, false, PCWSTR::null())?;
			Ok(Self(OwnedHandle::from_raw_handle(event.0)))
		}
	}

	fn handle(&self) -> HANDLE {
		HANDLE(self.0.as_raw_handle())
	}

	fn signal(&self) {
		let _ = unsafe { SetEvent(self.handle()) };
	}
}

struct Stream {
	client: IAudioClient,
	packets: IAudioCaptureClient,
}

impl Stream {
	fn start(
		client: IAudioClient,
		packets: IAudioCaptureClient,
	) -> Result<Self> {
		unsafe { client.Start()? };
		Ok(Self { client, packets })
	}

	fn wipe_unread_packets(&self) {
		for _ in 0..MOST_UNREAD_PACKETS {
			if !matches!(Packet::next(&self.packets), Ok(Some(_))) {
				return;
			}
		}
	}
}

impl Drop for Stream {
	fn drop(&mut self) {
		let _ = unsafe { self.client.Stop() };
		self.wipe_unread_packets();
		let _ = unsafe { self.client.Reset() };
	}
}

struct Packet<'a> {
	packets: &'a IAudioCaptureClient,
	data: *mut u8,
	samples: usize,
	silent: bool,
}

impl<'a> Packet<'a> {
	fn next(packets: &'a IAudioCaptureClient) -> Result<Option<Self>> {
		let mut data = ptr::null_mut();
		let mut frames = 0;
		let mut flags = 0;
		unsafe {
			if packets.GetNextPacketSize()? == 0 {
				return Ok(None);
			}
			packets.GetBuffer(
				&mut data,
				&mut frames,
				&mut flags,
				None,
				None,
			)?;
		}
		if frames == 0 || data.is_null() {
			return Ok(None);
		}
		Ok(Some(Self {
			packets,
			data,
			samples: frames as usize,
			silent: flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0,
		}))
	}

	fn deliver(&self, worker: &mut Worker, chunk: &mut [i16]) -> bool {
		let mut delivered = 0;
		while delivered < self.samples {
			let count = chunk.len().min(self.samples - delivered);
			let pcm = &mut chunk[..count];
			self.copy(delivered, pcm);
			if !worker.deliver(pcm) {
				return false;
			}
			delivered += count;
		}
		true
	}

	fn copy(&self, from: usize, pcm: &mut [i16]) {
		if self.silent {
			pcm.zeroize();
			return;
		}
		unsafe {
			ptr::copy_nonoverlapping(
				self.data.add(from * BYTES_PER_SAMPLE),
				pcm.as_mut_ptr().cast(),
				size_of_val(pcm),
			);
		}
	}

	fn wipe(&self) {
		let length = self.samples * BYTES_PER_SAMPLE;
		if is_writable(self.data, length) {
			unsafe { slice::from_raw_parts_mut(self.data, length) }.zeroize();
		}
	}
}

impl Drop for Packet<'_> {
	fn drop(&mut self) {
		self.wipe();
		let _ = unsafe { self.packets.ReleaseBuffer(self.samples as u32) };
	}
}

fn is_writable(data: *mut u8, length: usize) -> bool {
	let mut region = MEMORY_BASIC_INFORMATION::default();
	let described = unsafe {
		VirtualQuery(
			Some(data.cast_const().cast()),
			&mut region,
			size_of::<MEMORY_BASIC_INFORMATION>(),
		)
	};
	let end = region.BaseAddress as usize + region.RegionSize;
	described != 0
		&& region.State == MEM_COMMIT
		&& region.Protect == PAGE_READWRITE
		&& data as usize + length <= end
}

#[cfg(test)]
mod tests;

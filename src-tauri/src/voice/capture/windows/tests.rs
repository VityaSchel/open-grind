use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Condvar, Mutex};
use std::time::Instant;

use windows::core::{implement, Interface, Ref, BOOL, GUID};
use windows::Win32::Foundation::{E_FAIL, E_NOTIMPL};
use windows::Win32::Media::Audio::Endpoints::{
	IAudioEndpointVolumeCallback, IAudioEndpointVolume_Impl,
};
use windows::Win32::Media::Audio::{
	IAudioCaptureClient_Impl, IAudioClient_Impl, AUDCLNT_SHAREMODE,
};

use super::*;
use crate::voice::capture::PcmReceiver;

const LONG_ENOUGH: Duration = Duration::from_secs(10);

fn failed(code: HRESULT) -> Trouble {
	Trouble::System(Error::from_hresult(code))
}

#[test]
fn access_that_needed_a_prompt_never_starts_the_recording() {
	assert_eq!(access_given(Ok(()), true), Ok(Access::JustGranted));
	assert_eq!(access_given(Ok(()), false), Ok(Access::Granted));
}

#[test]
fn a_refusal_without_a_prompt_is_final() {
	let denied = || Err(Error::from_hresult(E_ACCESSDENIED));

	assert_eq!(access_given(denied(), true), Ok(Access::Declined));
	assert_eq!(access_given(denied(), false), Ok(Access::Blocked));
}

fn prompted(
	required: bool,
	answered: bool,
	outcome: Result<()>,
) -> std::result::Result<Access, OpenError> {
	let required = Cell::new(required);
	let (opened, prompted) = watching_for_a_prompt(
		|| required.get(),
		|| {
			required.set(required.get() && !answered);
			outcome
		},
	);
	access_given(opened, prompted)
}

#[test]
fn every_attempt_waiting_behind_a_prompt_counts_as_prompted() {
	assert_eq!(prompted(true, true, Ok(())), Ok(Access::JustGranted));
	assert_eq!(
		prompted(true, true, Err(Error::from_hresult(E_ACCESSDENIED))),
		Ok(Access::Declined)
	);
}

#[test]
fn a_slow_microphone_is_not_taken_for_a_prompt() {
	let (opened, prompted) = watching_for_a_prompt(
		|| false,
		|| {
			thread::sleep(Duration::from_millis(1100));
			Ok(())
		},
	);

	assert_eq!(access_given(opened, prompted), Ok(Access::Granted));
	assert_eq!(
		self::prompted(false, false, Err(Error::from_hresult(E_ACCESSDENIED))),
		Ok(Access::Blocked)
	);
}

#[test]
fn a_prompt_that_never_came_does_not_stop_the_recording() {
	assert_eq!(prompted(true, false, Ok(())), Ok(Access::Granted));
}

#[test]
fn refusals_to_open_are_told_apart() {
	for (code, expected) in [
		(MICROPHONE_MISSING, OpenError::NoMicrophone),
		(AUDCLNT_E_DEVICE_INVALIDATED, OpenError::NoMicrophone),
		(AUDCLNT_E_ENDPOINT_CREATE_FAILED, OpenError::NoMicrophone),
		(E_ACCESSDENIED, OpenError::Blocked),
		(AUDCLNT_E_DEVICE_IN_USE, OpenError::Busy),
	] {
		assert_eq!(OpenError::from(failed(code)), expected, "{code:?}");
	}
	assert!(matches!(
		OpenError::from(failed(E_FAIL)),
		OpenError::Failed(_)
	));
}

#[test]
fn failures_while_recording_are_told_apart() {
	for (code, expected) in [
		(AUDCLNT_E_DEVICE_INVALIDATED, CaptureFailure::DeviceLost),
		(AUDCLNT_E_RESOURCES_INVALIDATED, CaptureFailure::DeviceLost),
		(E_ACCESSDENIED, CaptureFailure::Silenced),
		(AUDCLNT_E_DEVICE_IN_USE, CaptureFailure::Interrupted),
	] {
		assert_eq!(CaptureFailure::from(failed(code)), expected, "{code:?}");
	}
}

#[test]
fn only_writable_memory_is_wiped() {
	static CONSTANT: [u8; 4] = [7; 4];
	let mut writable = vec![7_u8; 4];

	assert!(is_writable(writable.as_mut_ptr(), writable.len()));
	assert!(!is_writable(CONSTANT.as_ptr().cast_mut(), CONSTANT.len()));
}

#[derive(Default)]
struct Tape {
	packets: Vec<Vec<i16>>,
	released: usize,
	calls: Vec<&'static str>,
}

type SharedTape = Arc<Mutex<Tape>>;

fn tape_of(packets: usize) -> SharedTape {
	Arc::new(Mutex::new(Tape {
		packets: vec![vec![7; 160]; packets],
		..Default::default()
	}))
}

fn calls(tape: &SharedTape) -> Vec<&'static str> {
	tape.lock().expect("tape").calls.clone()
}

fn is_wiped(tape: &SharedTape) -> bool {
	let tape = tape.lock().expect("tape");
	tape.packets.iter().flatten().all(|sample| *sample == 0)
}

#[implement(IAudioClient, IAudioCaptureClient)]
struct FakeDevice(SharedTape);

impl FakeDevice_Impl {
	fn note(&self, call: &'static str) {
		self.0.lock().expect("tape").calls.push(call);
	}
}

impl IAudioClient_Impl for FakeDevice_Impl {
	fn Initialize(
		&self,
		_sharemode: AUDCLNT_SHAREMODE,
		_streamflags: u32,
		_duration: i64,
		_periodicity: i64,
		_format: *const WAVEFORMATEX,
		_session: *const GUID,
	) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn GetBufferSize(&self) -> Result<u32> {
		Err(E_NOTIMPL.into())
	}

	fn GetStreamLatency(&self) -> Result<i64> {
		Err(E_NOTIMPL.into())
	}

	fn GetCurrentPadding(&self) -> Result<u32> {
		Err(E_NOTIMPL.into())
	}

	fn IsFormatSupported(
		&self,
		_sharemode: AUDCLNT_SHAREMODE,
		_format: *const WAVEFORMATEX,
		_closest: *mut *mut WAVEFORMATEX,
	) -> HRESULT {
		E_NOTIMPL
	}

	fn GetMixFormat(&self) -> Result<*mut WAVEFORMATEX> {
		Err(E_NOTIMPL.into())
	}

	fn GetDevicePeriod(
		&self,
		_default: *mut i64,
		_minimum: *mut i64,
	) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn Start(&self) -> Result<()> {
		self.note("start");
		Ok(())
	}

	fn Stop(&self) -> Result<()> {
		self.note("stop");
		Ok(())
	}

	fn Reset(&self) -> Result<()> {
		self.note("reset");
		Ok(())
	}

	fn SetEventHandle(&self, _event: HANDLE) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn GetService(
		&self,
		_interface: *const GUID,
		_service: *mut *mut c_void,
	) -> Result<()> {
		Err(E_NOTIMPL.into())
	}
}

impl IAudioCaptureClient_Impl for FakeDevice_Impl {
	fn GetBuffer(
		&self,
		data: *mut *mut u8,
		frames: *mut u32,
		flags: *mut u32,
		_position: *mut u64,
		_counter: *mut u64,
	) -> Result<()> {
		let mut tape = self.0.lock().expect("tape");
		let unread = tape.released;
		let packet = tape.packets.get_mut(unread).ok_or(E_FAIL)?;
		unsafe {
			*data = packet.as_mut_ptr().cast();
			*frames = packet.len() as u32;
			*flags = 0;
		}
		Ok(())
	}

	fn ReleaseBuffer(&self, _frames: u32) -> Result<()> {
		self.note("release");
		self.0.lock().expect("tape").released += 1;
		Ok(())
	}

	fn GetNextPacketSize(&self) -> Result<u32> {
		let tape = self.0.lock().expect("tape");
		let next = tape.packets.get(tape.released);
		Ok(next.map_or(0, |packet| packet.len() as u32))
	}
}

#[derive(Clone, Copy)]
#[implement(IAudioEndpointVolume)]
struct FakeControls {
	muted: Option<bool>,
	level: Option<f32>,
}

impl IAudioEndpointVolume_Impl for FakeControls_Impl {
	fn RegisterControlChangeNotify(
		&self,
		_notify: Ref<'_, IAudioEndpointVolumeCallback>,
	) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn UnregisterControlChangeNotify(
		&self,
		_notify: Ref<'_, IAudioEndpointVolumeCallback>,
	) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn GetChannelCount(&self) -> Result<u32> {
		Err(E_NOTIMPL.into())
	}

	fn SetMasterVolumeLevel(
		&self,
		_decibels: f32,
		_context: *const GUID,
	) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn SetMasterVolumeLevelScalar(
		&self,
		_level: f32,
		_context: *const GUID,
	) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn GetMasterVolumeLevel(&self) -> Result<f32> {
		Err(E_NOTIMPL.into())
	}

	fn GetMasterVolumeLevelScalar(&self) -> Result<f32> {
		self.level.ok_or(E_FAIL.into())
	}

	fn SetChannelVolumeLevel(
		&self,
		_channel: u32,
		_decibels: f32,
		_context: *const GUID,
	) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn SetChannelVolumeLevelScalar(
		&self,
		_channel: u32,
		_level: f32,
		_context: *const GUID,
	) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn GetChannelVolumeLevel(&self, _channel: u32) -> Result<f32> {
		Err(E_NOTIMPL.into())
	}

	fn GetChannelVolumeLevelScalar(&self, _channel: u32) -> Result<f32> {
		Err(E_NOTIMPL.into())
	}

	fn SetMute(&self, _muted: BOOL, _context: *const GUID) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn GetMute(&self) -> Result<BOOL> {
		self.muted.map(BOOL::from).ok_or(E_FAIL.into())
	}

	fn GetVolumeStepInfo(
		&self,
		_step: *mut u32,
		_steps: *mut u32,
	) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn VolumeStepUp(&self, _context: *const GUID) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn VolumeStepDown(&self, _context: *const GUID) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn QueryHardwareSupport(&self) -> Result<u32> {
		Err(E_NOTIMPL.into())
	}

	fn GetVolumeRange(
		&self,
		_quietest: *mut f32,
		_loudest: *mut f32,
		_step: *mut f32,
	) -> Result<()> {
		Err(E_NOTIMPL.into())
	}
}

fn silences(controls: FakeControls) -> bool {
	is_silenced(&controls.into())
}

#[test]
fn a_microphone_that_is_muted_or_turned_down_to_nothing_is_silenced() {
	for (muted, level) in [
		(Some(true), Some(1.0)),
		(Some(true), None),
		(Some(false), Some(0.0)),
		(None, Some(0.0)),
	] {
		let controls = FakeControls { muted, level };
		assert!(silences(controls), "{muted:?} {level:?}");
	}
}

#[test]
fn a_microphone_that_is_turned_up_or_has_no_controls_is_not_silenced() {
	for (muted, level) in [
		(Some(false), Some(0.01)),
		(Some(false), None),
		(None, Some(1.0)),
		(None, None),
	] {
		let controls = FakeControls { muted, level };
		assert!(!silences(controls), "{muted:?} {level:?}");
	}
}

#[derive(Default)]
struct Receiver {
	failures: Mutex<Vec<CaptureFailure>>,
	failed: Condvar,
	accept: AtomicBool,
	over: AtomicBool,
}

impl PcmReceiver for Receiver {
	fn receive(&self, _pcm: &[i16]) -> bool {
		self.accept.load(Ordering::SeqCst)
	}

	fn fail(&self, failure: CaptureFailure) {
		self.failures.lock().expect("failures").push(failure);
		self.failed.notify_all();
	}

	fn wanted(&self) -> bool {
		!self.over.load(Ordering::SeqCst)
	}
}

fn accepting() -> Arc<Receiver> {
	let receiver = Receiver::default();
	receiver.accept.store(true, Ordering::SeqCst);
	Arc::new(receiver)
}

fn record_from(
	tape: &SharedTape,
	receiver: &Arc<Receiver>,
	first_buffer: Duration,
	is_muted: impl Fn() -> bool + Send + 'static,
) -> std::result::Result<CaptureThread, OpenError> {
	let device = tape.clone();
	let stop = Arc::new(Event::new(Reset::Manual).expect("event"));
	let stopping = stop.clone();
	CaptureThread::start(
		first_buffer,
		PcmSink::new(receiver.clone()),
		move || stopping.signal(),
		move |worker| {
			let client: IAudioClient = FakeDevice(device).into();
			let packets = client.cast()?;
			let ready = Event::new(Reset::Automatic)?;
			let signals = [stop.handle(), ready.handle()];
			record(worker, client, packets, signals, is_muted)
		},
	)
}

#[test]
fn a_session_that_ended_while_opening_never_starts_the_device() {
	let tape = tape_of(1);
	let receiver = accepting();
	receiver.over.store(true, Ordering::SeqCst);

	let opened = record_from(&tape, &receiver, LONG_ENOUGH, || false);

	assert!(matches!(opened.err(), Some(OpenError::Failed(_))));
	assert_eq!(calls(&tape), Vec::<&str>::new());
}

#[test]
fn audio_left_unread_is_wiped_between_the_stop_and_the_reset() {
	let tape = tape_of(3);
	let receiver = Arc::new(Receiver::default());

	let microphone = record_from(&tape, &receiver, LONG_ENOUGH, || false)
		.expect("an open microphone");
	Box::new(microphone).close();

	assert_eq!(
		calls(&tape),
		["start", "release", "stop", "release", "release", "reset"]
	);
	assert!(is_wiped(&tape));
}

#[test]
fn a_session_that_ends_before_the_first_sound_stops_the_device() {
	let tape = tape_of(0);
	let receiver = accepting();
	let ended = receiver.clone();
	let ending = thread::spawn(move || {
		thread::sleep(Duration::from_millis(100));
		ended.over.store(true, Ordering::SeqCst);
	});

	let opening = Instant::now();
	let opened = record_from(&tape, &receiver, LONG_ENOUGH, || false);

	ending.join().expect("ending");
	assert!(matches!(opened.err(), Some(OpenError::Failed(_))));
	assert!(opening.elapsed() < LONG_ENOUGH / 2);
	assert_eq!(calls(&tape), ["start", "stop", "reset"]);
}

#[test]
fn a_slow_microphone_may_take_longer_than_a_later_silence() {
	let tape = tape_of(0);
	let slow = tape.clone();
	let sounding = thread::spawn(move || {
		thread::sleep(SILENCE_TIMEOUT + MUTE_RECHECK);
		slow.lock().expect("tape").packets.push(vec![7; 160]);
	});

	let opened = record_from(&tape, &accepting(), LONG_ENOUGH, || false);

	sounding.join().expect("sound");
	assert!(opened.is_ok(), "{:?}", opened.err());
}

#[test]
fn a_microphone_that_goes_quiet_is_a_lost_device() {
	let receiver = accepting();

	let microphone = record_from(&tape_of(1), &receiver, LONG_ENOUGH, || false)
		.expect("an open microphone");

	let failure = wait_for_failure(&receiver);
	drop(microphone);
	assert_eq!(failure, [CaptureFailure::DeviceLost]);
}

#[test]
fn a_microphone_muted_while_recording_is_silenced() {
	let receiver = accepting();
	let (mute, muted) = mpsc::channel::<()>();

	let microphone =
		record_from(&tape_of(1), &receiver, LONG_ENOUGH, move || {
			muted.try_recv().is_ok()
		})
		.expect("an open microphone");
	mute.send(()).expect("mute");

	let failure = wait_for_failure(&receiver);
	drop(microphone);
	assert_eq!(failure, [CaptureFailure::Silenced]);
}

#[test]
fn a_microphone_turned_down_while_recording_is_silenced() {
	let receiver = accepting();
	let (turn_down, turned_down) = mpsc::channel::<()>();

	let microphone =
		record_from(&tape_of(1), &receiver, LONG_ENOUGH, move || {
			let level = turned_down.try_recv().map_or(1.0, |()| 0.0);
			silences(FakeControls {
				muted: Some(false),
				level: Some(level),
			})
		})
		.expect("an open microphone");
	turn_down.send(()).expect("turn down");

	let failure = wait_for_failure(&receiver);
	drop(microphone);
	assert_eq!(failure, [CaptureFailure::Silenced]);
}

fn wait_for_failure(receiver: &Receiver) -> Vec<CaptureFailure> {
	let failures = receiver.failures.lock().expect("failures");
	let (failures, _) = receiver
		.failed
		.wait_timeout_while(failures, LONG_ENOUGH, |failures| {
			failures.is_empty()
		})
		.expect("failures");
	failures.clone()
}

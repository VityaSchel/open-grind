use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use super::super::feed::lock;
use super::*;
use crate::voice::capture::{PcmReceiver, PcmSink};

#[derive(Default)]
struct Listener {
	received: Mutex<Vec<i16>>,
	failures: Mutex<Vec<CaptureFailure>>,
	ended: AtomicBool,
}

impl PcmReceiver for Listener {
	fn receive(&self, pcm: &[i16]) -> bool {
		lock(&self.received).extend_from_slice(pcm);
		true
	}

	fn fail(&self, failure: CaptureFailure) {
		lock(&self.failures).push(failure);
	}

	fn wanted(&self) -> bool {
		!self.ended.load(Ordering::SeqCst)
	}
}

fn filled(storage: &mut [i16], bytes: u32) -> AudioQueueBuffer {
	AudioQueueBuffer {
		mAudioDataBytesCapacity: u32::try_from(size_of_val(storage))
			.expect("small buffer"),
		mAudioData: NonNull::from(storage).cast(),
		mAudioDataByteSize: bytes,
		mUserData: null_mut(),
		mPacketDescriptionCapacity: 0,
		mPacketDescriptions: null(),
		mPacketDescriptionCount: 0,
	}
}

fn deliver(feed: &Arc<Feed>, buffer: &mut AudioQueueBuffer) {
	unsafe {
		on_input(
			Arc::as_ptr(feed).cast_mut().cast(),
			null_mut(),
			buffer,
			NonNull::dangling(),
			0,
			null(),
		);
	}
}

#[test]
fn a_buffer_holds_twenty_milliseconds_of_mono_16_bit_audio() {
	assert_eq!(BUFFER_MILLIS, 20);
	assert_eq!(buffer_bytes(16_000, BUFFER_MILLIS), 640);
	let format = mono_pcm16();
	assert_eq!(
		format.mBytesPerFrame,
		format.mChannelsPerFrame * format.mBitsPerChannel / 8
	);
	assert_eq!(format.mBytesPerPacket, format.mBytesPerFrame);
	assert_eq!(
		buffer_bytes(SAMPLE_RATE, BUFFER_MILLIS) % format.mBytesPerFrame,
		0
	);
}

#[test]
fn the_short_buffers_together_outlast_a_late_callback() {
	let queued = BUFFERS as u32 * BUFFER_MILLIS;

	assert!((120..=200).contains(&queued), "{queued} ms");
}

#[test]
fn only_the_filled_part_of_a_buffer_is_handed_over() {
	let mut storage = [5_i16; 8];
	let mut buffer = filled(&mut storage, 6);

	let samples = unsafe { samples(NonNull::from(&mut buffer)) };

	assert_eq!(samples, [5; 3]);
}

#[test]
fn a_byte_count_beyond_the_buffer_is_cut_to_its_size() {
	let mut storage = [5_i16; 4];
	let mut buffer = filled(&mut storage, 4_000);

	let samples = unsafe { samples(NonNull::from(&mut buffer)) };

	assert_eq!(samples.len(), 4);
}

#[test]
fn half_a_sample_at_the_end_is_not_handed_over() {
	let mut storage = [5_i16; 4];
	let mut buffer = filled(&mut storage, 5);

	let samples = unsafe { samples(NonNull::from(&mut buffer)) };

	assert_eq!(samples.len(), 2);
}

#[test]
fn a_delivered_buffer_reaches_the_receiver_and_is_wiped() {
	let listener = Arc::new(Listener::default());
	let feed = Feed::new(PcmSink::new(listener.clone()));
	let mut storage = [9_i16; 4];
	let mut buffer = filled(&mut storage, 8);

	deliver(&feed, &mut buffer);

	assert_eq!(*lock(&listener.received), [9; 4]);
	assert_eq!(storage, [0; 4]);
}

#[test]
fn a_buffer_delivered_after_closing_is_wiped_without_being_heard() {
	let listener = Arc::new(Listener::default());
	let feed = Feed::new(PcmSink::new(listener.clone()));
	let mut storage = [9_i16; 4];
	let mut buffer = filled(&mut storage, 8);
	feed.close();

	deliver(&feed, &mut buffer);

	assert!(lock(&listener.received).is_empty());
	assert!(lock(&listener.failures).is_empty());
	assert_eq!(storage, [0; 4]);
}

#[test]
fn a_buffer_that_cannot_be_queued_again_fails_the_recording() {
	let listener = Arc::new(Listener::default());
	let feed = Feed::new(PcmSink::new(listener.clone()));
	let mut storage = [9_i16; 4];
	let mut buffer = filled(&mut storage, 8);

	deliver(&feed, &mut buffer);

	assert!(matches!(
		lock(&listener.failures).as_slice(),
		[CaptureFailure::Failed(_)]
	));
	assert!(!feed.wanted());
}

#[test]
fn a_queue_is_not_started_for_a_session_that_ended_meanwhile() {
	let listener = Arc::new(Listener::default());
	let feed = Feed::new(PcmSink::new(listener.clone()));
	let queue = ManuallyDrop::new(Queue {
		raw: null_mut(),
		buffers: [null_mut(); BUFFERS],
		context: Arc::as_ptr(&feed),
		feed,
	});
	listener.ended.store(true, Ordering::SeqCst);

	assert_eq!(
		queue.start(),
		Err(OpenError::Failed(
			"the capture ended before it began".into()
		))
	);
}

#[test]
fn a_queue_waits_for_audio_hardware_that_is_still_switching() {
	let mut answers = [CANNOT_START_YET, CANNOT_START_YET, 0].into_iter();

	let started =
		start_once_settled(|| Ok(()), || answers.next().expect("an answer"));

	assert!(started.is_ok());
	assert_eq!(answers.next(), None);
}

#[test]
fn a_queue_stops_waiting_once_the_session_is_over() {
	let attempts = std::cell::Cell::new(0);

	let started = start_once_settled(
		|| match attempts.get() {
			0..3 => Ok(()),
			_ => Err(OpenError::NoMicrophone),
		},
		|| {
			attempts.set(attempts.get() + 1);
			CANNOT_START_YET
		},
	);

	assert!(matches!(started, Err(OpenError::NoMicrophone)));
	assert_eq!(attempts.get(), 3);
}

#[test]
fn a_queue_that_cannot_start_at_all_is_not_started_again() {
	let mut attempts = 0;

	let started = start_once_settled(
		|| Ok(()),
		|| {
			attempts += 1;
			PERMISSIONS
		},
	);

	assert!(matches!(started, Err(OpenError::Blocked)));
	assert_eq!(attempts, 1);
}

#[test]
fn a_queue_that_stops_while_it_records_lost_its_device() {
	let listener = Arc::new(Listener::default());
	let feed = Feed::new(PcmSink::new(listener.clone()));
	assert!(feed.accept(|| &mut []));

	report_stopped(&feed);
	assert!(lock(&listener.failures).is_empty());

	let mut pcm = [1_i16; 4];
	assert!(feed.accept(|| &mut pcm));
	report_stopped(&feed);
	assert_eq!(*lock(&listener.failures), [system::stopped_by_itself()]);
}

#[test]
fn a_queue_reset_by_the_system_stopped_instead_of_failing() {
	assert_eq!(failure("step", -66_632), system::stopped_by_itself());
}

#[test]
fn a_status_of_zero_is_no_error() {
	assert_eq!(check("step", 0), Ok(()));
}

#[test]
fn queue_errors_name_the_microphone_or_the_permission() {
	assert_eq!(check("step", -66_680), Err(OpenError::NoMicrophone));
	assert_eq!(check("step", -66_676), Err(OpenError::Blocked));
}

#[test]
fn an_unknown_error_names_the_step_and_the_code() {
	assert_eq!(
		check("AudioQueueStart", -66_681),
		Err(OpenError::Failed(
			"AudioQueueStart failed with -66681".into()
		))
	);
	assert_eq!(
		check("AudioQueueStart", i32::from_be_bytes(*b"what")),
		Err(OpenError::Failed(
			"AudioQueueStart failed with what (2003329396)".into()
		))
	);
}

#[test]
fn a_queue_error_while_recording_says_what_happened_to_the_microphone() {
	assert_eq!(failure("step", -66_680), CaptureFailure::DeviceLost);
	assert_eq!(failure("step", -66_676), CaptureFailure::Silenced);
	assert_eq!(
		failure("step", -66_671),
		CaptureFailure::Failed("step failed with -66671".into())
	);
}

#[test]
fn a_code_that_is_not_text_is_spelled_as_a_number() {
	assert_eq!(spell(-1), "-1");
	assert_eq!(spell(0), "0");
	assert_eq!(spell(i32::from_be_bytes(*b"!dev")), "!dev (560227702)");
}

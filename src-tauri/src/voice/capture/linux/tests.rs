use std::ffi::{CStr, CString};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use pulseaudio::protocol::port_info::{
	PortAvailable, PortDirection, PortInfo, PortType,
};
use pulseaudio::protocol::stream::BufferAttr;
use pulseaudio::protocol::{
	ChannelMap, ChannelVolume, Command, PulseError, RecordStreamMovedParams,
	SampleFormat, SourceInfo, SourceOutputInfo, StreamSuspendedParams, Volume,
};
use zeroize::Zeroizing;

use super::fake_server::{
	audible_stream, filter, microphone, FakeServer, TempDir, FILTER_INDEX,
	MICROPHONE, MICROPHONE_INDEX,
};
use super::pulse::COOKIE_LENGTH;
use super::{capture, LinuxMicrophone, Patience};
use crate::voice::capture::worker::{CaptureThread, CLOSE_TIMEOUT};
use crate::voice::capture::{
	Access, CaptureFailure, Microphone, OpenError, OpenMicrophone, PcmReceiver,
	PcmSink,
};

type Script = fn(&mut FakeServer);

const CHANNEL: u32 = 9;
const LONG_ENOUGH: Duration = Duration::from_secs(10);
const ENDLESS: Duration = Duration::from_secs(20);
const QUIET: Duration = Duration::from_millis(150);

const PATIENT: Patience = Patience {
	first_buffer: ENDLESS,
	silence: ENDLESS,
	settling: Duration::ZERO,
	recheck: ENDLESS,
};

#[derive(Default)]
struct Heard {
	pcm: Vec<i16>,
	failures: Vec<CaptureFailure>,
	calls: usize,
}

struct Receiver {
	heard: Mutex<Heard>,
	changed: Condvar,
	accept: bool,
	over: AtomicBool,
}

impl Receiver {
	fn new(accept: bool) -> Arc<Self> {
		Arc::new(Self {
			heard: Mutex::default(),
			changed: Condvar::new(),
			accept,
			over: AtomicBool::new(false),
		})
	}

	fn wait_for(&self, reached: impl Fn(&Heard) -> bool) -> bool {
		let heard = self.heard.lock().expect("heard");
		let (_heard, timeout) = self
			.changed
			.wait_timeout_while(heard, LONG_ENOUGH, |heard| !reached(heard))
			.expect("heard");
		!timeout.timed_out()
	}

	fn pcm(&self) -> Vec<i16> {
		self.heard.lock().expect("heard").pcm.clone()
	}

	fn failures(&self) -> Vec<CaptureFailure> {
		self.heard.lock().expect("heard").failures.clone()
	}

	fn calls(&self) -> usize {
		self.heard.lock().expect("heard").calls
	}
}

impl PcmReceiver for Receiver {
	fn receive(&self, pcm: &[i16]) -> bool {
		let mut heard = self.heard.lock().expect("heard");
		heard.pcm.extend_from_slice(pcm);
		heard.calls += 1;
		self.changed.notify_all();
		self.accept
	}

	fn fail(&self, failure: CaptureFailure) {
		let mut heard = self.heard.lock().expect("heard");
		heard.failures.push(failure);
		self.changed.notify_all();
	}

	fn wanted(&self) -> bool {
		!self.over.load(Ordering::SeqCst)
	}
}

struct Session {
	receiver: Arc<Receiver>,
	outcome: Result<CaptureThread, OpenError>,
	server: JoinHandle<FakeServer>,
}

fn open_with(
	patience: Patience,
	receiver: Arc<Receiver>,
	script: impl FnOnce(&mut FakeServer) + Send + 'static,
) -> Session {
	let (client, server) = UnixStream::pair().expect("socket pair");
	let server = thread::spawn(move || {
		let mut server = FakeServer::new(server);
		script(&mut server);
		server
	});
	let outcome = capture(
		client,
		Zeroizing::new([7; COOKIE_LENGTH]),
		patience,
		PcmSink::new(receiver.clone()),
	);
	Session {
		receiver,
		outcome,
		server,
	}
}

fn open(script: impl FnOnce(&mut FakeServer) + Send + 'static) -> Session {
	open_with(PATIENT, Receiver::new(true), script)
}

impl Session {
	fn refusal(self) -> OpenError {
		let refusal = self.outcome.err().expect("a refusal");
		self.server.join().expect("server");
		assert_eq!(self.receiver.pcm(), Vec::<i16>::new());
		assert_eq!(self.receiver.failures(), []);
		refusal
	}

	fn failure(self) -> CaptureFailure {
		let capture = self.outcome.expect("an open microphone");
		assert!(
			self.receiver.wait_for(|heard| !heard.failures.is_empty()),
			"the failure should be reported",
		);
		let server = self.server.join().expect("server");
		Box::new(capture).close();
		drop(server);
		let failures = self.receiver.failures();
		assert_eq!(failures.len(), 1, "reported once: {failures:?}");
		failures.into_iter().next().expect("failure")
	}
}

fn refusal_for_source(source: SourceInfo) -> OpenError {
	open(move |server| {
		server.greet();
		server.describe_source(&source);
	})
	.refusal()
}

fn failure_after_first_buffer(
	script: impl FnOnce(&mut FakeServer) + Send + 'static,
) -> CaptureFailure {
	open(move |server| {
		server.start_stream(CHANNEL);
		server.audio(CHANNEL, &[1]);
		script(server);
	})
	.failure()
}

fn port(name: &CStr, available: PortAvailable) -> PortInfo {
	PortInfo {
		name: name.to_owned(),
		port_type: PortType::Unknown,
		description: None,
		dir: PortDirection::Input,
		priority: 1,
		available,
		availability_group: None,
	}
}

#[test]
fn audio_reaches_the_receiver_in_order_until_the_microphone_is_closed() {
	let session = open(|server| {
		server.start_stream(CHANNEL);
		server.audio(CHANNEL, &[1, -2, i16::MAX]);
		server.audio(CHANNEL, &[i16::MIN, 5]);
	});
	let capture = session.outcome.expect("an open microphone");
	assert!(session.receiver.wait_for(|heard| heard.pcm.len() == 5));
	let mut server = session.server.join().expect("server");

	Box::new(capture).close();

	server.wait_until_abandoned();
	assert!(!server.try_audio(CHANNEL, &[6]));
	assert_eq!(session.receiver.pcm(), [1, -2, i16::MAX, i16::MIN, 5]);
	assert_eq!(session.receiver.failures(), []);
}

#[test]
fn opening_waits_for_the_first_buffer() {
	let opening = Instant::now();
	let session = open(|server| {
		server.start_stream(CHANNEL);
		thread::sleep(QUIET);
		server.audio(CHANNEL, &[1]);
	});

	assert!(session.outcome.is_ok());
	assert!(opening.elapsed() >= QUIET);
	assert_eq!(session.receiver.pcm(), [1]);
}

#[test]
fn the_stream_is_mono_speech_audio_pinned_to_the_checked_microphone() {
	let (seen, stream) = mpsc::channel();
	let session = open(move |server| {
		server.greet();
		server.describe_source(&microphone());
		let _ = seen.send(server.attach_stream(CHANNEL));
		server.describe_stream(&audible_stream());
		server.audio(CHANNEL, &[1]);
	});
	assert!(session.outcome.is_ok());

	let stream = stream.recv().expect("stream request");
	assert_eq!(stream.sample_spec.format, SampleFormat::S16Le);
	assert_eq!(stream.sample_spec.channels, 1);
	assert_eq!(stream.sample_spec.sample_rate, 16_000);
	assert_eq!(stream.channel_map, ChannelMap::mono());
	assert_eq!(stream.source_index, None);
	assert_eq!(stream.source_name.as_deref(), Some(MICROPHONE));
	assert_eq!(stream.buffer_attr.fragment_size, 640);
	assert_eq!(stream.buffer_attr.max_length, 32_000);
	assert!(stream.flags.no_move);
	assert!(stream.flags.fail_on_suspend);
	assert!(!stream.flags.start_corked);
}

#[test]
fn the_stream_asks_for_its_own_volume_instead_of_a_remembered_one() {
	let (seen, stream) = mpsc::channel();
	let session = open(move |server| {
		server.greet();
		server.describe_source(&microphone());
		let _ = seen.send(server.attach_stream(CHANNEL));
		server.describe_stream(&audible_stream());
		server.audio(CHANNEL, &[1]);
	});
	assert!(session.outcome.is_ok());

	let stream = stream.recv().expect("stream request");
	assert_eq!(stream.flags.start_muted, Some(false));
	let volume = stream.cvolume.expect("a volume");
	assert_eq!(volume.channels(), [Volume::NORM]);
	assert!(stream.flags.relative_volume);
}

fn silenced_streams() -> [SourceOutputInfo; 2] {
	[
		SourceOutputInfo {
			muted: true,
			..audible_stream()
		},
		SourceOutputInfo {
			cvolume: ChannelVolume::muted(1),
			..audible_stream()
		},
	]
}

#[test]
fn a_stream_that_stays_muted_by_the_server_is_refused() {
	for stream in silenced_streams() {
		let refusal = open(move |server| {
			server.greet();
			server.describe_source(&microphone());
			server.attach_stream(CHANNEL);
			server.describe_stream(&stream);
		})
		.refusal();

		assert_eq!(refusal, OpenError::Muted);
	}
}

#[test]
fn a_stream_that_is_unmuted_a_moment_later_is_accepted() {
	let patience = Patience {
		settling: LONG_ENOUGH,
		..PATIENT
	};
	for stream in silenced_streams() {
		let session = open_with(patience, Receiver::new(true), move |server| {
			server.greet();
			server.describe_source(&microphone());
			server.attach_stream(CHANNEL);
			server.describe_stream(&stream);
			server.refuse_stream(PulseError::NoEntity);
			server.describe_stream(&audible_stream());
			server.audio(CHANNEL, &[1]);
		});

		assert!(session.outcome.is_ok());
	}
}

#[test]
fn a_stream_without_a_volume_is_not_taken_for_a_muted_one() {
	let session = open(|server| {
		server.greet();
		server.describe_source(&microphone());
		server.attach_stream(CHANNEL);
		server.describe_stream(&SourceOutputInfo {
			cvolume: ChannelVolume::muted(1),
			has_volume: false,
			..audible_stream()
		});
		server.audio(CHANNEL, &[1]);
	});

	assert!(session.outcome.is_ok());
}

#[test]
fn a_server_that_cannot_describe_the_stream_is_trusted() {
	let session = open(|server| {
		server.greet();
		server.describe_source(&microphone());
		server.attach_stream(CHANNEL);
		server.refuse_stream(PulseError::NoEntity);
		server.audio(CHANNEL, &[1]);
	});

	assert!(session.outcome.is_ok());
}

#[test]
fn audio_that_arrives_before_the_stream_was_checked_is_dropped() {
	let session = open(|server| {
		server.greet();
		server.describe_source(&microphone());
		server.attach_stream(CHANNEL);
		server.audio(CHANNEL, &[7; 40_000]);
		server.describe_stream(&audible_stream());
		server.audio(CHANNEL, &[1]);
	});

	assert!(session.outcome.is_ok());
	assert_eq!(session.receiver.pcm(), [1]);
}

#[test]
fn a_stream_lost_while_it_is_checked_is_refused() {
	let refusal = open(|server| {
		server.greet();
		server.describe_source(&microphone());
		server.attach_stream(CHANNEL);
		server.event(&Command::RecordStreamKilled(CHANNEL));
	})
	.refusal();

	assert_eq!(refusal, OpenError::NoMicrophone);
}

#[test]
fn the_whole_cookie_is_sent() {
	let session = open(|server| {
		server.start_stream(CHANNEL);
		server.audio(CHANNEL, &[1]);
	});

	let server = session.server.join().expect("server");
	assert_eq!(server.cookie, [7; COOKIE_LENGTH]);
}

#[test]
fn older_servers_are_spoken_to_in_their_own_version() {
	let session = open(|server| {
		server.greet_as(23);
		server.describe_source(&SourceInfo {
			ports: vec![port(c"mic", PortAvailable::Unknown)],
			..microphone()
		});
		server.attach_stream(CHANNEL);
		server.describe_stream(&audible_stream());
		server.audio(CHANNEL, &[1]);
	});

	assert!(session.outcome.is_ok());
}

#[test]
fn a_server_from_before_the_stream_formats_is_refused() {
	let refusal = open(|server| {
		server.authenticate_as(21);
		assert_eq!(server.unread_bytes(), 0);
	})
	.refusal();

	assert!(matches!(refusal, OpenError::Failed(_)), "{refusal:?}");
}

#[test]
fn a_packet_larger_than_the_buffer_arrives_whole() {
	let pcm: Vec<i16> = (0..9_001).collect();
	let expected = pcm.clone();
	let session = open(move |server| {
		server.start_stream(CHANNEL);
		server.audio(CHANNEL, &pcm);
	});

	assert!(session.outcome.is_ok());
	assert!(session
		.receiver
		.wait_for(|heard| heard.pcm.len() == expected.len()));
	assert_eq!(session.receiver.pcm(), expected);
}

#[test]
fn a_computer_without_any_source_has_no_microphone() {
	let refusal = open(|server| {
		server.greet();
		server.refuse_source(PulseError::NoEntity);
	})
	.refusal();

	assert_eq!(refusal, OpenError::NoMicrophone);
}

#[test]
fn the_sound_the_computer_plays_is_not_a_microphone() {
	let refusal = refusal_for_source(SourceInfo {
		monitor_of_sink_index: Some(0),
		monitor_of_sink_name: Some(CString::from(c"speakers")),
		..microphone()
	});

	assert_eq!(refusal, OpenError::NoMicrophone);
}

fn with_jacks(first: PortAvailable, active: PortAvailable) -> SourceInfo {
	SourceInfo {
		ports: vec![port(c"line", first), port(c"mic", active)],
		active_port: 1,
		..microphone()
	}
}

#[test]
fn a_source_whose_active_jack_is_unplugged_is_not_a_microphone() {
	for other in [PortAvailable::Yes, PortAvailable::No] {
		let refusal = refusal_for_source(with_jacks(other, PortAvailable::No));

		assert_eq!(refusal, OpenError::NoMicrophone, "{other:?}");
	}
}

#[test]
fn only_the_active_jack_has_to_be_usable() {
	for usable in [PortAvailable::Yes, PortAvailable::Unknown] {
		let session = open(move |server| {
			server.greet();
			server.describe_source(&with_jacks(PortAvailable::No, usable));
			server.attach_stream(CHANNEL);
			server.describe_stream(&audible_stream());
			server.audio(CHANNEL, &[1]);
		});

		assert!(session.outcome.is_ok(), "{usable:?}");
	}
}

#[test]
fn a_muted_microphone_is_refused() {
	let refusal = refusal_for_source(SourceInfo {
		muted: true,
		..microphone()
	});

	assert_eq!(refusal, OpenError::Muted);
}

fn turned_down(source: SourceInfo) -> SourceInfo {
	SourceInfo {
		cvolume: ChannelVolume::muted(2),
		..source
	}
}

#[test]
fn a_microphone_turned_down_to_nothing_is_refused() {
	let refusal = open(|server| {
		server.greet();
		server.describe_source(&turned_down(microphone()));
		server.attach_stream(CHANNEL);
		server.wait_until_abandoned();
	})
	.refusal();

	assert_eq!(refusal, OpenError::Muted);
}

#[test]
fn a_microphone_turned_down_behind_a_filter_is_refused() {
	let refusal = open(|server| {
		server.greet();
		server.describe_source(&turned_down(microphone()));
		let (tag, _) = server.expect_stream();
		server.create_stream(tag, CHANNEL, &filter(), false);
		server.describe_source_at(FILTER_INDEX, &filter());
		server.wait_until_abandoned();
	})
	.refusal();

	assert_eq!(refusal, OpenError::Muted);
}

#[test]
fn a_microphone_with_one_channel_turned_up_is_accepted() {
	let mut volume = ChannelVolume::muted(1);
	volume.push(Volume::from_u32_clamped(1));
	let session = open(move |server| {
		server.greet();
		server.describe_source(&SourceInfo {
			cvolume: volume,
			..microphone()
		});
		server.attach_stream(CHANNEL);
		server.describe_stream(&audible_stream());
		server.audio(CHANNEL, &[1]);
	});

	assert!(session.outcome.is_ok());
}

fn open_once_settled(settled: SourceInfo) -> Session {
	let patience = Patience {
		settling: LONG_ENOUGH,
		..PATIENT
	};
	open_with(patience, Receiver::new(true), move |server| {
		server.greet();
		server.describe_source(&turned_down(microphone()));
		server.attach_stream(CHANNEL);
		for source in [turned_down(microphone()), settled] {
			server.describe_source_at(MICROPHONE_INDEX, &source);
		}
		if server.try_describe_stream(&audible_stream()) {
			let _ = server.try_audio(CHANNEL, &[1]);
		}
	})
}

#[test]
fn a_volume_that_is_only_known_once_the_microphone_runs_is_waited_for() {
	let session = open_once_settled(microphone());

	assert!(session.outcome.is_ok(), "{:?}", session.outcome.err());
}

#[test]
fn a_microphone_that_turns_out_muted_or_unplugged_is_not_waited_for() {
	let muted = SourceInfo {
		muted: true,
		..microphone()
	};
	let unplugged = with_jacks(PortAvailable::Yes, PortAvailable::No);

	assert_eq!(open_once_settled(muted).refusal(), OpenError::Muted);
	assert_eq!(
		open_once_settled(unplugged).refusal(),
		OpenError::NoMicrophone
	);
}

#[test]
fn refusals_of_the_stream_are_told_apart() {
	for (error, expected) in [
		(PulseError::AccessDenied, OpenError::Blocked),
		(PulseError::AuthKey, OpenError::Blocked),
		(PulseError::Busy, OpenError::Busy),
		(PulseError::BadState, OpenError::Busy),
		(PulseError::NoEntity, OpenError::NoMicrophone),
	] {
		let refusal = open(move |server| {
			server.greet();
			server.describe_source(&microphone());
			let (tag, _) = server.expect_stream();
			server.error(tag, error);
		})
		.refusal();

		assert_eq!(refusal, expected, "{error:?}");
	}
}

#[test]
fn an_unknown_refusal_of_the_stream_says_what_happened() {
	let refusal = open(|server| {
		server.greet();
		server.describe_source(&microphone());
		let (tag, _) = server.expect_stream();
		server.error(tag, PulseError::NotSupported);
	})
	.refusal();

	assert_eq!(
		refusal,
		OpenError::Failed(
			"the audio server reported: Operation not supported".to_owned()
		)
	);
}

fn open_attached_to(peer: SourceInfo) -> Session {
	open(move |server| {
		server.greet();
		server.describe_source(&microphone());
		let (tag, _) = server.expect_stream();
		server.create_stream(tag, CHANNEL, &peer, false);
		server.describe_source_at(FILTER_INDEX, &peer);
		if server.try_describe_stream(&audible_stream()) {
			let _ = server.try_audio(CHANNEL, &[1]);
		}
	})
}

#[test]
fn a_stream_attached_to_a_filter_of_the_microphone_is_accepted() {
	let session = open_attached_to(filter());

	assert!(session.outcome.is_ok());
	assert_eq!(session.receiver.pcm(), [1]);
}

#[test]
fn a_stream_attached_to_an_unusable_source_is_refused() {
	for (peer, expected) in [
		(
			SourceInfo {
				name: CString::from(c"speakers.monitor"),
				monitor_of_sink_index: Some(1),
				..filter()
			},
			OpenError::NoMicrophone,
		),
		(
			SourceInfo {
				ports: vec![port(c"mic", PortAvailable::No)],
				..filter()
			},
			OpenError::NoMicrophone,
		),
		(
			SourceInfo {
				muted: true,
				..filter()
			},
			OpenError::Muted,
		),
		(turned_down(filter()), OpenError::Muted),
	] {
		assert_eq!(open_attached_to(peer).refusal(), expected);
	}
}

#[test]
fn a_stream_attached_to_an_unknown_source_is_refused() {
	let refusal = open(|server| {
		server.greet();
		server.describe_source(&microphone());
		let (tag, _) = server.expect_stream();
		server.create_stream(tag, CHANNEL, &filter(), false);
		server.refuse_source_at(FILTER_INDEX, PulseError::NoEntity);
	})
	.refusal();

	assert_eq!(refusal, OpenError::NoMicrophone);
}

#[test]
fn a_session_that_ended_before_the_stream_exists_never_starts_one() {
	let receiver = Receiver::new(true);
	let ended = receiver.clone();
	let refusal = open_with(PATIENT, receiver, move |server| {
		server.greet();
		ended.over.store(true, Ordering::SeqCst);
		server.describe_source(&microphone());
		assert_eq!(server.unread_bytes(), 0);
	})
	.refusal();

	assert!(matches!(refusal, OpenError::Failed(_)), "{refusal:?}");
}

#[test]
fn a_session_that_ends_before_the_first_sound_releases_the_microphone() {
	let receiver = Receiver::new(true);
	let ended = receiver.clone();
	let opening = Instant::now();
	let refusal = open_with(PATIENT, receiver, move |server| {
		server.start_stream(CHANNEL);
		ended.over.store(true, Ordering::SeqCst);
		server.wait_until_abandoned();
	})
	.refusal();

	assert!(matches!(refusal, OpenError::Failed(_)), "{refusal:?}");
	assert!(opening.elapsed() < LONG_ENOUGH / 2);
}

#[test]
fn a_stream_that_starts_suspended_is_busy() {
	let refusal = open(|server| {
		server.greet();
		server.describe_source(&microphone());
		let (tag, _) = server.expect_stream();
		server.create_stream(tag, CHANNEL, &microphone(), true);
	})
	.refusal();

	assert_eq!(refusal, OpenError::Busy);
}

#[test]
fn opening_gives_up_when_no_audio_arrives_and_releases_the_microphone() {
	let patience = Patience {
		first_buffer: QUIET,
		..PATIENT
	};
	let opening = Instant::now();
	let session = open_with(patience, Receiver::new(true), |server| {
		server.start_stream(CHANNEL);
		server.wait_until_abandoned();
	});
	assert!(opening.elapsed() < LONG_ENOUGH);

	assert!(matches!(session.refusal(), OpenError::Failed(_)));
}

#[test]
fn opening_gives_up_on_a_server_that_never_answers() {
	let patience = Patience {
		first_buffer: QUIET,
		..PATIENT
	};
	let refusal = open_with(patience, Receiver::new(true), |server| {
		server.wait_until_abandoned();
	})
	.refusal();

	assert!(matches!(refusal, OpenError::Failed(_)));
}

#[test]
fn a_slow_microphone_may_take_longer_than_a_later_silence() {
	let patience = Patience {
		silence: QUIET / 3,
		..PATIENT
	};
	let session = open_with(patience, Receiver::new(true), |server| {
		server.greet();
		server.describe_source(&microphone());
		let (tag, _) = server.expect_stream();
		thread::sleep(QUIET);
		server.create_stream(tag, CHANNEL, &microphone(), false);
		server.describe_stream(&audible_stream());
		thread::sleep(QUIET);
		server.event(&Command::Started(CHANNEL));
		thread::sleep(QUIET);
		server.audio(CHANNEL, &[1]);
	});

	assert!(session.outcome.is_ok(), "{:?}", session.outcome.err());
}

#[test]
fn a_server_that_hangs_up_while_opening_is_a_failure() {
	let refusal = open(|server| {
		server.greet();
		server.hang_up();
	})
	.refusal();

	assert_eq!(
		refusal,
		OpenError::Failed("the audio server closed the connection".to_owned())
	);
}

#[test]
fn a_killed_stream_is_a_lost_device() {
	let failure = failure_after_first_buffer(|server| {
		server.event(&Command::RecordStreamKilled(CHANNEL));
	});

	assert_eq!(failure, CaptureFailure::DeviceLost);
}

#[test]
fn a_stream_moved_to_another_device_is_a_lost_device() {
	let failure = failure_after_first_buffer(|server| {
		server.event(&Command::RecordStreamMoved(RecordStreamMovedParams {
			stream_index: CHANNEL,
			device_index: 6,
			device_name: CString::from(c"other"),
			device_suspended: false,
			buffer_attr: BufferAttr::default(),
			configured_source_latency: 0,
		}));
	});

	assert_eq!(failure, CaptureFailure::DeviceLost);
}

#[test]
fn a_suspended_stream_is_an_interruption() {
	let failure = failure_after_first_buffer(|server| {
		server.event(&Command::RecordStreamSuspended(StreamSuspendedParams {
			stream_index: CHANNEL,
			suspended: true,
		}));
	});

	assert_eq!(failure, CaptureFailure::Interrupted);
}

#[test]
fn a_notice_that_the_stream_runs_does_not_end_it() {
	let session = open(|server| {
		server.start_stream(CHANNEL);
		server.audio(CHANNEL, &[1]);
		server.event(&Command::RecordStreamSuspended(StreamSuspendedParams {
			stream_index: CHANNEL,
			suspended: false,
		}));
		server.audio(CHANNEL, &[2]);
	});

	assert!(session.outcome.is_ok());
	assert!(session.receiver.wait_for(|heard| heard.pcm == [1, 2]));
	assert_eq!(session.receiver.failures(), []);
}

#[test]
fn a_server_error_after_the_start_ends_the_recording() {
	let failure = failure_after_first_buffer(|server| {
		server.error(u32::MAX, PulseError::Io);
	});

	assert_eq!(
		failure,
		CaptureFailure::Failed(
			"the audio server reported: An IO error occurred".to_owned()
		)
	);
}

#[test]
fn a_source_that_disappears_after_the_start_is_a_lost_device() {
	let failure = failure_after_first_buffer(|server| {
		server.error(u32::MAX, PulseError::NoEntity);
	});

	assert_eq!(failure, CaptureFailure::DeviceLost);
}

#[test]
fn a_server_that_hangs_up_ends_the_recording() {
	let failure = failure_after_first_buffer(FakeServer::hang_up);

	assert_eq!(
		failure,
		CaptureFailure::Failed(
			"the audio server closed the connection".to_owned()
		)
	);
}

#[test]
fn malformed_messages_end_the_recording() {
	let scripts: [(&str, Script); 3] = [
		("not plain audio", |server| {
			server.frame(CHANNEL, &[1, 2, 3])
		}),
		("data for channel 10", |server| {
			server.audio(CHANNEL + 1, &[1])
		}),
		("a command of 1048576 bytes", FakeServer::oversized_command),
	];
	for (reason, script) in scripts {
		assert_eq!(
			failure_after_first_buffer(script),
			CaptureFailure::Failed(format!(
				"the audio server sent a malformed message: {reason}"
			)),
		);
	}
}

fn failure_when_rechecked(
	script: impl FnOnce(&mut FakeServer) + Send + 'static,
) -> CaptureFailure {
	let patience = Patience {
		recheck: Duration::ZERO,
		..PATIENT
	};
	open_with(patience, Receiver::new(true), move |server| {
		server.start_stream(CHANNEL);
		server.audio(CHANNEL, &[1]);
		script(server);
	})
	.failure()
}

#[test]
fn a_microphone_muted_while_recording_is_silenced() {
	let failure = failure_when_rechecked(|server| {
		server.describe_source_at(
			MICROPHONE_INDEX,
			&SourceInfo {
				muted: true,
				..microphone()
			},
		);
	});

	assert_eq!(failure, CaptureFailure::Silenced);
}

#[test]
fn a_microphone_turned_down_while_recording_is_silenced() {
	let failure = failure_when_rechecked(|server| {
		server.describe_source_at(MICROPHONE_INDEX, &turned_down(microphone()));
	});

	assert_eq!(failure, CaptureFailure::Silenced);
}

fn record_filtered(
	script: impl FnOnce(&mut FakeServer) + Send + 'static,
) -> Session {
	let patience = Patience {
		recheck: Duration::ZERO,
		..PATIENT
	};
	open_with(patience, Receiver::new(true), move |server| {
		server.start_filtered_stream(CHANNEL);
		server.audio(CHANNEL, &[1]);
		script(server);
	})
}

#[test]
fn a_filter_silenced_while_recording_is_noticed() {
	for silenced in [
		SourceInfo {
			muted: true,
			..filter()
		},
		turned_down(filter()),
	] {
		let failure = record_filtered(move |server| {
			server.describe_source_at(FILTER_INDEX, &silenced);
		})
		.failure();

		assert_eq!(failure, CaptureFailure::Silenced);
	}
}

#[test]
fn the_microphone_behind_a_filter_is_rechecked_too() {
	for (microphone, expected) in [
		(
			SourceInfo {
				muted: true,
				..microphone()
			},
			CaptureFailure::Silenced,
		),
		(turned_down(microphone()), CaptureFailure::Silenced),
		(
			with_jacks(PortAvailable::Yes, PortAvailable::No),
			CaptureFailure::DeviceLost,
		),
	] {
		let failure = record_filtered(move |server| {
			server.describe_source_at(FILTER_INDEX, &filter());
			server.describe_stream(&audible_stream());
			server.describe_source_at(MICROPHONE_INDEX, &microphone);
		})
		.failure();

		assert_eq!(failure, expected);
	}
}

fn find_the_microphone(server: &mut FakeServer) {
	server.refuse_source_at(FILTER_INDEX, PulseError::NoEntity);
	server.refuse_stream(PulseError::NoEntity);
	server.describe_source_at(MICROPHONE_INDEX, &microphone());
}

fn miss_the_microphone(server: &mut FakeServer) {
	server.refuse_source_at(FILTER_INDEX, PulseError::NoEntity);
	server.refuse_stream(PulseError::NoEntity);
	server.refuse_source_at(MICROPHONE_INDEX, PulseError::NoEntity);
}

#[test]
fn a_microphone_that_stays_away_behind_a_filter_is_a_lost_device() {
	let failure = record_filtered(|server| {
		find_the_microphone(server);
		miss_the_microphone(server);
		miss_the_microphone(server);
	})
	.failure();

	assert_eq!(failure, CaptureFailure::DeviceLost);
}

#[test]
fn a_microphone_missing_for_a_moment_behind_a_filter_is_kept() {
	let session = record_filtered(|server| {
		miss_the_microphone(server);
		find_the_microphone(server);
		miss_the_microphone(server);
		find_the_microphone(server);
		server.audio(CHANNEL, &[2]);
	});

	assert!(session.outcome.is_ok());
	let _server = session.server.join().expect("server");
	assert!(session.receiver.wait_for(|heard| heard.pcm == [1, 2]));
	assert_eq!(session.receiver.failures(), []);
}

#[test]
fn a_microphone_unplugged_while_recording_is_a_lost_device() {
	let failure = failure_when_rechecked(|server| {
		server.describe_source_at(
			MICROPHONE_INDEX,
			&with_jacks(PortAvailable::Yes, PortAvailable::No),
		);
	});

	assert_eq!(failure, CaptureFailure::DeviceLost);
}

#[test]
fn a_stream_muted_while_recording_is_silenced() {
	for stream in silenced_streams() {
		let failure = failure_when_rechecked(move |server| {
			server.describe_source_at(MICROPHONE_INDEX, &microphone());
			server.describe_stream(&stream);
		});

		assert_eq!(failure, CaptureFailure::Silenced);
	}
}

#[test]
fn a_refused_recheck_ends_the_recording() {
	let failure = failure_when_rechecked(|server| {
		server.refuse_source_at(MICROPHONE_INDEX, PulseError::AccessDenied);
	});

	assert!(matches!(failure, CaptureFailure::Failed(_)), "{failure:?}");
}

#[test]
fn a_healthy_microphone_is_rechecked_again_and_again() {
	let patience = Patience {
		recheck: Duration::ZERO,
		..PATIENT
	};
	let session = open_with(patience, Receiver::new(true), |server| {
		server.start_stream(CHANNEL);
		server.audio(CHANNEL, &[1]);
		server.describe_source_at(MICROPHONE_INDEX, &microphone());
		server.describe_stream(&audible_stream());
		server.audio(CHANNEL, &[2]);
		for _ in 0..2 {
			server.refuse_source_at(MICROPHONE_INDEX, PulseError::NoEntity);
			server.refuse_stream(PulseError::NoEntity);
		}
		server.audio(CHANNEL, &[3]);
		server.describe_source_at(MICROPHONE_INDEX, &microphone());
	});

	assert!(session.outcome.is_ok());
	let _server = session.server.join().expect("server");
	assert!(session.receiver.wait_for(|heard| heard.pcm == [1, 2, 3]));
	assert_eq!(session.receiver.failures(), []);
}

#[test]
fn a_slow_answer_to_a_recheck_still_counts() {
	let failure = failure_when_rechecked(|server| {
		for _ in 0..20 {
			server.audio(CHANNEL, &[1]);
		}
		server.describe_source_at(
			MICROPHONE_INDEX,
			&SourceInfo {
				muted: true,
				..microphone()
			},
		);
	});

	assert_eq!(failure, CaptureFailure::Silenced);
}

#[test]
fn a_microphone_that_goes_quiet_is_a_lost_device() {
	let patience = Patience {
		silence: QUIET,
		..PATIENT
	};
	let failure = open_with(patience, Receiver::new(true), |server| {
		server.start_stream(CHANNEL);
		server.audio(CHANNEL, &[1]);
		server.wait_until_abandoned();
	})
	.failure();

	assert_eq!(failure, CaptureFailure::DeviceLost);
}

#[test]
fn chatter_without_audio_does_not_hide_a_lost_device() {
	let patience = Patience {
		silence: QUIET,
		..PATIENT
	};
	let talking = Arc::new(AtomicBool::new(true));
	let keep_talking = talking.clone();
	let session = open_with(patience, Receiver::new(true), move |server| {
		server.start_stream(CHANNEL);
		server.audio(CHANNEL, &[1]);
		while keep_talking.load(Ordering::SeqCst) {
			let _ = server.try_event(&Command::Started(CHANNEL));
			thread::sleep(QUIET / 10);
		}
	});

	let lost = session
		.receiver
		.wait_for(|heard| !heard.failures.is_empty());
	talking.store(false, Ordering::SeqCst);

	assert!(lost);
	assert_eq!(session.failure(), CaptureFailure::DeviceLost);
}

#[test]
fn closing_interrupts_a_pending_read_without_reporting_a_failure() {
	let session = open(|server| {
		server.start_stream(CHANNEL);
		server.audio(CHANNEL, &[1]);
		server.wait_until_abandoned();
	});
	let capture = session.outcome.expect("an open microphone");

	let closing = Instant::now();
	Box::new(capture).close();

	assert!(closing.elapsed() < CLOSE_TIMEOUT);
	session.server.join().expect("server");
	assert_eq!(session.receiver.failures(), []);
}

#[test]
fn nothing_is_handed_over_once_closing_returned() {
	let session = open(|server| {
		server.start_stream(CHANNEL);
		while server.try_audio(CHANNEL, &[1; 320]) {}
	});
	let capture = session.outcome.expect("an open microphone");
	assert!(session.receiver.wait_for(|heard| heard.calls > 20));

	Box::new(capture).close();

	let calls = session.receiver.calls();
	session.server.join().expect("server");
	thread::sleep(QUIET);
	assert_eq!(session.receiver.calls(), calls);
	assert_eq!(session.receiver.failures(), []);
}

#[test]
fn closing_a_microphone_whose_server_already_died_returns_at_once() {
	let session = open(|server| {
		server.start_stream(CHANNEL);
		server.audio(CHANNEL, &[1]);
		server.hang_up();
	});
	let capture = session.outcome.expect("an open microphone");
	assert!(session
		.receiver
		.wait_for(|heard| !heard.failures.is_empty()));

	let closing = Instant::now();
	Box::new(capture).close();

	assert!(closing.elapsed() < CLOSE_TIMEOUT);
	assert_eq!(session.receiver.failures().len(), 1);
}

#[test]
fn a_receiver_that_wants_no_more_audio_releases_the_microphone_itself() {
	let session = open_with(PATIENT, Receiver::new(false), |server| {
		server.start_stream(CHANNEL);
		server.audio(CHANNEL, &[1]);
		let _ = server.try_audio(CHANNEL, &[2]);
		server.wait_until_abandoned();
	});
	let capture = session.outcome.expect("an open microphone");

	session.server.join().expect("server");
	assert_eq!(session.receiver.pcm(), [1]);
	assert_eq!(session.receiver.failures(), []);
	Box::new(capture).close();
}

#[test]
fn a_microphone_that_is_dropped_is_released() {
	let session = open(|server| {
		server.start_stream(CHANNEL);
		server.audio(CHANNEL, &[1]);
		server.wait_until_abandoned();
	});

	drop(session.outcome);

	session.server.join().expect("server");
	assert_eq!(session.receiver.failures(), []);
}

struct ClosingReceiver {
	microphone: Mutex<mpsc::Receiver<CaptureThread>>,
	closed: mpsc::Sender<()>,
}

impl PcmReceiver for ClosingReceiver {
	fn receive(&self, pcm: &[i16]) -> bool {
		if pcm == [2] {
			let microphone = self
				.microphone
				.lock()
				.expect("microphone")
				.recv_timeout(LONG_ENOUGH)
				.expect("microphone");
			Box::new(microphone).close();
			let _ = self.closed.send(());
		}
		true
	}

	fn fail(&self, _failure: CaptureFailure) {}

	fn wanted(&self) -> bool {
		true
	}
}

#[test]
fn closing_from_inside_the_callback_does_not_wait_for_itself() {
	let (client, server) = UnixStream::pair().expect("socket pair");
	let (handover, microphone) = mpsc::channel();
	let (closed, closing) = mpsc::channel();
	let server = thread::spawn(move || {
		let mut server = FakeServer::new(server);
		server.start_stream(CHANNEL);
		server.audio(CHANNEL, &[1]);
		server.audio(CHANNEL, &[2]);
		server.wait_until_abandoned();
	});
	let microphone = capture(
		client,
		Zeroizing::new([0; COOKIE_LENGTH]),
		PATIENT,
		PcmSink::new(Arc::new(ClosingReceiver {
			microphone: Mutex::new(microphone),
			closed,
		})),
	)
	.expect("an open microphone");

	let started = Instant::now();
	handover.send(microphone).expect("receiver");

	assert_eq!(closing.recv_timeout(LONG_ENOUGH), Ok(()));
	assert!(started.elapsed() < CLOSE_TIMEOUT);
	server.join().expect("server");
}

fn serve(
	listener: UnixListener,
	script: impl FnOnce(&mut FakeServer) + Send + 'static,
) -> JoinHandle<()> {
	thread::spawn(move || {
		let (socket, _) = listener.accept().expect("client");
		script(&mut FakeServer::new(socket));
	})
}

fn microphone_at(sockets: Vec<PathBuf>) -> LinuxMicrophone {
	LinuxMicrophone::with(Arc::new(move || sockets.clone()), PATIENT)
}

async fn access_with(
	name: &str,
	script: impl FnOnce(&mut FakeServer) + Send + 'static,
) -> Result<Access, OpenError> {
	let dir = TempDir::new(name);
	let path = dir.path().join("native");
	let server = serve(UnixListener::bind(&path).expect("listener"), script);
	let access = microphone_at(vec![path]).request_access().await;
	server.join().expect("server");
	access
}

#[tokio::test]
async fn access_is_granted_without_starting_a_stream() {
	let access = access_with("granted", |server| {
		server.greet();
		server.describe_source(&microphone());
		assert_eq!(server.unread_bytes(), 0);
	})
	.await;

	assert_eq!(access, Ok(Access::Granted));
}

#[tokio::test]
async fn a_volume_is_not_judged_before_the_microphone_runs() {
	let access = access_with("volume", |server| {
		server.greet();
		server.describe_source(&turned_down(microphone()));
	})
	.await;

	assert_eq!(access, Ok(Access::Granted));
}

#[tokio::test]
async fn access_reports_what_is_wrong_with_the_microphone() {
	let missing = access_with("missing", |server| {
		server.greet();
		server.refuse_source(PulseError::NoEntity);
	})
	.await;
	let muted = access_with("muted", |server| {
		server.greet();
		server.describe_source(&SourceInfo {
			muted: true,
			..microphone()
		});
	})
	.await;

	assert_eq!(missing, Err(OpenError::NoMicrophone));
	assert_eq!(muted, Err(OpenError::Muted));
}

#[tokio::test]
async fn access_gives_up_on_a_server_that_never_answers() {
	let dir = TempDir::new("hung");
	let path = dir.path().join("native");
	let server = serve(
		UnixListener::bind(&path).expect("listener"),
		FakeServer::wait_until_abandoned,
	);
	let patience = Patience {
		first_buffer: QUIET,
		..PATIENT
	};
	let microphone =
		LinuxMicrophone::with(Arc::new(move || vec![path.clone()]), patience);

	let asking = Instant::now();
	let access = microphone.request_access().await;

	server.join().expect("server");
	assert!(matches!(access, Err(OpenError::Failed(_))), "{access:?}");
	assert!(asking.elapsed() < LONG_ENOUGH / 2);
}

#[tokio::test]
async fn access_without_an_audio_server_is_a_failure() {
	let access = microphone_at(Vec::new()).request_access().await;

	assert!(matches!(access, Err(OpenError::Failed(_))), "{access:?}");
}

#[test]
fn the_microphone_opens_through_the_server_socket() {
	let dir = TempDir::new("open");
	let path = dir.path().join("native");
	let server =
		serve(UnixListener::bind(&path).expect("listener"), |server| {
			server.start_stream(CHANNEL);
			server.audio(CHANNEL, &[4, 2]);
			server.wait_until_abandoned();
		});
	let receiver = Receiver::new(true);

	let open = microphone_at(vec![path])
		.open(PcmSink::new(receiver.clone()))
		.expect("an open microphone");
	open.close();

	server.join().expect("server");
	assert_eq!(receiver.pcm(), [4, 2]);
}

use super::*;
use crate::pin_support::{braced_block, squashed};
use crate::voice::capture::PcmReceiver;

#[derive(Default)]
struct Listener(Mutex<Vec<CaptureFailure>>);

impl PcmReceiver for Listener {
	fn receive(&self, _pcm: &[i16]) -> bool {
		true
	}

	fn fail(&self, failure: CaptureFailure) {
		lock(&self.0).push(failure);
	}

	fn wanted(&self) -> bool {
		true
	}
}

const FINE: Condition = Condition {
	alive: true,
	muted: Some(0),
	volume: Some(0.5),
};

fn change(device: AudioObjectID, ticket: usize) {
	unsafe {
		on_device_changed(
			device,
			1,
			NonNull::from(&ALIVE),
			without_provenance_mut(ticket),
		);
	}
}

fn watching() -> (Arc<Listener>, Arc<Feed>, usize) {
	let listener = Arc::new(Listener::default());
	let feed = Feed::new(PcmSink::new(listener.clone()));
	let ticket = NEXT_TICKET.fetch_add(1, Ordering::Relaxed);
	lock(&WATCHERS).push((ticket, Arc::downgrade(&feed)));
	(listener, feed, ticket)
}

#[test]
fn only_an_undetermined_permission_can_be_asked_for() {
	assert_eq!(standing(AVAuthorizationStatus::NotDetermined), None);
	assert_eq!(
		standing(AVAuthorizationStatus::Authorized),
		Some(Access::Granted)
	);
	for status in [
		AVAuthorizationStatus::Denied,
		AVAuthorizationStatus::Restricted,
		AVAuthorizationStatus(99),
	] {
		assert_eq!(standing(status), Some(Access::Blocked));
	}
}

#[test]
fn a_vanished_device_means_no_microphone_and_a_hogged_one_is_busy() {
	assert_eq!(refusal_of(560_227_702), Some(OpenError::NoMicrophone));
	assert_eq!(refusal_of(560_947_818), Some(OpenError::NoMicrophone));
	assert_eq!(refusal_of(560_492_391), Some(OpenError::Busy));
	assert_eq!(refusal_of(-50), None);
}

#[test]
fn a_device_that_does_not_exist_is_not_alive() {
	assert_eq!(
		Condition::of(AudioObjectID::MAX),
		Condition {
			alive: false,
			muted: None,
			volume: None,
		}
	);
	assert!(uid(AudioObjectID::MAX).is_none());
	assert_eq!(usable(AudioObjectID::MAX), Err(OpenError::NoMicrophone));
}

#[test]
fn a_muted_microphone_is_refused() {
	let muted = Condition {
		muted: Some(1),
		..FINE
	};

	assert_eq!(muted.trouble(), Some(CaptureFailure::Silenced));
	assert_eq!(refusal_after(&CaptureFailure::Silenced), OpenError::Muted);
}

#[test]
fn a_microphone_turned_all_the_way_down_is_refused_as_muted() {
	let turned_down = Condition {
		volume: Some(0.0),
		..FINE
	};

	assert_eq!(turned_down.trouble(), Some(CaptureFailure::Silenced));
}

#[test]
fn a_quiet_microphone_or_one_without_controls_is_usable() {
	let quiet = Condition {
		volume: Some(0.01),
		..FINE
	};
	let without_controls = Condition {
		muted: None,
		volume: None,
		..FINE
	};

	for condition in [FINE, quiet, without_controls] {
		assert_eq!(condition.trouble(), None);
	}
}

#[test]
fn a_muted_device_that_is_gone_is_a_lost_one() {
	let gone = Condition {
		alive: false,
		muted: Some(1),
		volume: Some(0.0),
	};

	assert_eq!(gone.trouble(), Some(CaptureFailure::DeviceLost));
}

#[test]
fn the_mute_switch_and_the_input_level_are_watched() {
	let watched = WATCHED.map(|property| {
		(property.mSelector, property.mScope, property.mElement)
	});

	let input = kAudioObjectPropertyScopeInput;
	let main = kAudioObjectPropertyElementMain;
	assert!(watched.contains(&(kAudioDevicePropertyMute, input, main)));
	assert!(watched.contains(&(kAudioDevicePropertyVolumeScalar, input, main)));
	assert!(watched.contains(&(
		kAudioDevicePropertyDeviceIsAlive,
		kAudioObjectPropertyScopeGlobal,
		main
	)));
}

#[test]
fn muting_the_microphone_while_recording_ends_the_recording() {
	let (listener, _feed, ticket) = watching();

	report(ticket, FINE);
	assert!(lock(&listener.0).is_empty());

	report(
		ticket,
		Condition {
			muted: Some(1),
			..FINE
		},
	);
	assert_eq!(*lock(&listener.0), [CaptureFailure::Silenced]);
}

#[test]
fn a_dead_device_fails_the_feed_that_watches_it() {
	let (listener, _feed, ticket) = watching();

	change(AudioObjectID::MAX, ticket);

	assert_eq!(*lock(&listener.0), [CaptureFailure::DeviceLost]);
}

#[test]
fn a_late_report_about_an_unwatched_device_is_ignored() {
	let (listener, _feed, ticket) = watching();
	drop(Watch {
		device: AudioObjectID::MAX,
		ticket,
	});

	change(AudioObjectID::MAX, ticket);

	assert!(lock(&listener.0).is_empty());
	assert!(watcher(ticket).is_none());
}

#[test]
fn watching_a_device_that_is_gone_is_refused() {
	let feed = Feed::new(PcmSink::new(Arc::new(Listener::default())));

	assert_eq!(
		Watch::start(AudioObjectID::MAX, &feed).err(),
		Some(OpenError::NoMicrophone)
	);
}

#[test]
fn a_queue_that_stops_by_itself_lost_its_device() {
	assert_eq!(stopped_by_itself(), CaptureFailure::DeviceLost);
}

#[test]
fn the_mute_switch_and_the_input_level_of_this_machine_are_read() {
	let Some(device) = default_input() else {
		return;
	};

	let condition = Condition::of(device);

	assert_eq!(condition.muted.is_some(), has(device, &MUTE));
	assert_eq!(condition.volume.is_some(), has(device, &VOLUME));
}

#[test]
fn a_silent_microphone_is_refused_before_anyone_is_asked_for_permission() {
	let source = include_str!("macos.rs");
	let access =
		squashed(braced_block(source, "macos.rs", "fn request_access("));
	let checked = access
		.find("usable(default_input().ok_or(OpenError::NoMicrophone)?)?;")
		.expect("request_access no longer checks the default input");
	let asked = access
		.find("ask(media)")
		.expect("request_access no longer asks for permission");
	assert!(checked < asked);
}

#[test]
fn the_display_stays_awake_for_as_long_as_the_recording_is_kept() {
	let source = include_str!("macos.rs");
	let block = |start: &str| squashed(braced_block(source, "macos.rs", start));
	let kept = "record(Feed::new(sink),AwakeDisplay::keep(),|feed|{";
	assert!(block("fn open(").contains(kept));
	let display = "NSActivityOptions::IdleDisplaySleepDisabled";
	assert!(block("fn keep(").contains(display));
	let given_back = "endActivity(&self.0)";
	assert!(block("impl Drop for AwakeDisplay").contains(given_back));
}

use super::queue::Status;
use crate::voice::capture::{Access, CaptureFailure, OpenError};

const PERMISSION_UNDETERMINED: Status = code(b"undt");
const PERMISSION_GRANTED: Status = code(b"grnt");

const IS_BUSY: Status = code(b"!act");
const CANNOT_INTERRUPT_OTHERS: Status = code(b"!int");
const SIRI_IS_RECORDING: Status = code(b"siri");
const CANNOT_START_RECORDING: Status = code(b"!rec");
const INSUFFICIENT_PRIORITY: Status = code(b"!pri");
const RESOURCE_NOT_AVAILABLE: Status = code(b"!res");
const MISSING_ENTITLEMENT: Status = code(b"ent?");

const INTERRUPTION_ENDED: usize = 0;

const fn code(letters: &[u8; 4]) -> Status {
	Status::from_be_bytes(*letters)
}

pub fn refusal_of(status: Status) -> Option<OpenError> {
	match status {
		IS_BUSY
		| CANNOT_INTERRUPT_OTHERS
		| SIRI_IS_RECORDING
		| CANNOT_START_RECORDING
		| INSUFFICIENT_PRIORITY
		| RESOURCE_NOT_AVAILABLE => Some(OpenError::Busy),
		MISSING_ENTITLEMENT => Some(OpenError::Blocked),
		_ => None,
	}
}

pub fn stopped_by_itself() -> CaptureFailure {
	CaptureFailure::Interrupted
}

pub struct Wakefulness {
	holders: usize,
	disabled_before: bool,
}

impl Wakefulness {
	pub const fn new() -> Self {
		Self {
			holders: 0,
			disabled_before: false,
		}
	}

	pub fn hold(&mut self, disabled: bool) {
		if self.holders == 0 {
			self.disabled_before = disabled;
		}
		self.holders += 1;
	}

	pub fn release(&mut self) -> Option<bool> {
		self.holders = self.holders.checked_sub(1)?;
		(self.holders == 0).then_some(self.disabled_before)
	}
}

pub fn standing(permission: usize) -> Option<Access> {
	match Status::try_from(permission) {
		Ok(PERMISSION_UNDETERMINED) => None,
		Ok(PERMISSION_GRANTED) => Some(Access::Granted),
		Ok(_) | Err(_) => Some(Access::Blocked),
	}
}

pub fn input_changed(started: &str, current: Option<&str>) -> bool {
	current != Some(started)
}

pub fn interruption_began(kind: Option<usize>) -> bool {
	kind != Some(INTERRUPTION_ENDED)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_call_or_siri_holding_the_microphone_is_reported_as_busy() {
		for code in [
			560_030_580,
			560_557_684,
			1_936_290_409,
			561_145_187,
			561_017_449,
			561_145_203,
		] {
			assert_eq!(refusal_of(code), Some(OpenError::Busy), "{code}");
		}
	}

	#[test]
	fn an_unknown_session_error_is_left_to_the_caller() {
		assert_eq!(refusal_of(-50), None);
		assert_eq!(refusal_of(2_003_329_396), None);
	}

	#[test]
	fn only_an_undetermined_permission_can_be_asked_for() {
		assert_eq!(standing(0x756e_6474), None);
		assert_eq!(standing(0x6772_6e74), Some(Access::Granted));
		assert_eq!(standing(0x6465_6e79), Some(Access::Blocked));
		assert_eq!(standing(0), Some(Access::Blocked));
		assert_eq!(standing(usize::MAX), Some(Access::Blocked));
	}

	#[test]
	fn the_same_input_survives_a_route_change() {
		assert!(!input_changed(
			"Built-In Microphone",
			Some("Built-In Microphone")
		));
	}

	#[test]
	fn another_input_or_none_counts_as_a_lost_device() {
		assert!(input_changed(
			"Built-In Microphone",
			Some("Wired Microphone")
		));
		assert!(input_changed("Built-In Microphone", None));
	}

	#[test]
	fn a_queue_the_system_stopped_was_interrupted() {
		assert_eq!(stopped_by_itself(), CaptureFailure::Interrupted);
	}

	#[test]
	fn the_screen_may_sleep_again_once_nobody_records() {
		for disabled in [false, true] {
			let mut wakefulness = Wakefulness::new();

			wakefulness.hold(disabled);

			assert_eq!(wakefulness.release(), Some(disabled));
		}
	}

	#[test]
	fn the_screen_stays_awake_when_a_recording_starts_before_the_last_one_let_go(
	) {
		let mut wakefulness = Wakefulness::new();

		wakefulness.hold(false);
		wakefulness.hold(true);

		assert_eq!(wakefulness.release(), None);
		assert_eq!(wakefulness.release(), Some(false));
	}

	#[test]
	fn a_screen_that_was_never_held_awake_is_left_alone() {
		assert_eq!(Wakefulness::new().release(), None);
	}

	#[test]
	fn only_the_end_of_an_interruption_is_ignored() {
		assert!(interruption_began(Some(1)));
		assert!(interruption_began(None));
		assert!(!interruption_began(Some(0)));
	}
}

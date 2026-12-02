use super::{
	Admission, KillSwitch, PendingStop, ServerCall, Stop, StopGate,
	STOP_RETRY_SECONDS,
};
use crate::credential::Credential;
use crate::fixtures::REFERENCE_PUBLIC;
use crate::ledger::{Ledger, RelayCommitment};
use crate::maintenance::{
	CheckStart, CheckTrigger, LookupAnswer, Maintenance, UnenrollAnswer, Upkeep,
};
use crate::registrar::{Registrar, RelayOutcome};
use crate::test_support::{
	other_record, survives, Device, Killable, Phone, Process, Steps,
	AUTH_SECRET, NOW, OLD, P256DH, PROFILE,
};

const HOUR: i64 = 3_600;

type Switch<'p, 'd> = KillSwitch<'p, Killable<'d>, Phone<'d>>;

fn registrar<'p, 'd>(
	process: &'p Process<'d>,
	kill_switch: &'p Switch<'p, 'd>,
) -> Registrar<'p, Killable<'d>, Phone<'d>, Switch<'p, 'd>> {
	Registrar::in_lane(
		&process.ledger,
		&process.phone,
		kill_switch,
		&process.lane,
	)
}

fn check(
	process: &Process<'_>,
	kill_switch: &Switch<'_, '_>,
	trigger: CheckTrigger,
) -> Upkeep {
	let maintenance = Maintenance::new(kill_switch);
	let (upkeep, target) = match maintenance.start_check(trigger) {
		CheckStart::Skip(upkeep) => (upkeep, None),
		CheckStart::Lookup(target) => {
			let answer = if process.server_call(kill_switch, ServerCall::Lookup)
			{
				LookupAnswer::Ready(Some(OLD.to_owned()))
			} else {
				LookupAnswer::Retry {
					after_seconds: None,
				}
			};
			(maintenance.looked_up(&target, answer), Some(target))
		}
	};
	match (&upkeep, target) {
		(Upkeep::Stop(stop), _) => {
			kill_switch.fire_on(*stop);
		}
		(Upkeep::Adopt(token), Some(target)) => {
			crate::test_support::ready_now(
				registrar(process, kill_switch).adopt(&target, token),
			);
		}
		_ if process.ledger.registration_due() => {
			crate::test_support::ready_now(
				registrar(process, kill_switch).register(),
			);
		}
		_ => {}
	}
	upkeep
}

fn unenroll_job(
	process: &Process<'_>,
	kill_switch: &Switch<'_, '_>,
) -> RelayOutcome {
	let mut unenrolls = Maintenance::new(kill_switch).unenrolls();
	while let Some(record) = unenrolls.next_record() {
		let answer = if process.server_call(kill_switch, ServerCall::Unenroll) {
			UnenrollAnswer::Done
		} else {
			UnenrollAnswer::Retry
		};
		unenrolls.answered(&record, answer);
	}
	unenrolls.outcome()
}

type Trigger = fn(&Process<'_>, &Switch<'_, '_>);

const TRIGGERS: [(&str, Trigger); 8] = [
	("check", |process, kill_switch| {
		check(process, kill_switch, CheckTrigger::Scheduled);
	}),
	("app open", |process, kill_switch| {
		check(process, kill_switch, CheckTrigger::AppOpened);
	}),
	("background refresh", |process, kill_switch| {
		process.phone.device.advance(HOUR);
		check(process, kill_switch, CheckTrigger::Scheduled);
	}),
	("setup keys", |process, kill_switch| {
		process.server_call(kill_switch, ServerCall::Keys);
	}),
	("setup enroll", |process, kill_switch| {
		process.server_call(kill_switch, ServerCall::Enroll);
	}),
	("lookup", |process, kill_switch| {
		process.server_call(kill_switch, ServerCall::Lookup);
	}),
	("unenroll job", |process, kill_switch| {
		process.ledger.queue_unenroll(&other_record()).unwrap();
		unenroll_job(process, kill_switch);
	}),
	("register job", |process, kill_switch| {
		crate::test_support::ready_now(
			registrar(process, kill_switch).register(),
		);
	}),
];

const EFFECTS: [&str; 5] = [
	"unregister distributor",
	"cancel jobs",
	"schedule orphan cleanup",
	"leave relay",
	"attempt",
];

fn trigger(name: &str) -> Trigger {
	TRIGGERS
		.iter()
		.find(|(trigger, _)| *trigger == name)
		.map(|(_, run)| *run)
		.expect("trigger")
}

fn assert_unused(device: &Device, label: &str) {
	assert_eq!(device.server_calls(), Vec::<String>::new(), "{label}");
	assert!(!device.grindr.registered_any(), "{label}");
}

fn assert_stopped(
	process: &Process<'_>,
	kill_switch: &Switch<'_, '_>,
	stop: Stop,
	label: &str,
) {
	assert!(!kill_switch.unfinished(), "{label}");
	assert_eq!(process.ledger.instance(), None, "{label}");
	assert_eq!(process.ledger.take_stop().unwrap(), Some(stop), "{label}");
	crate::test_support::ready_now(
		registrar(process, kill_switch).delete_orphans(),
	);
	assert!(
		process.phone.device.grindr.live_tokens().is_empty(),
		"{label}"
	);
}

#[test]
fn stops_keep_their_wire_names_and_an_unknown_or_alarm_one_reads_as_unverified()
{
	for (stop, wire) in [
		(Stop::Unverified, "unverified"),
		(Stop::Outdated, "outdated"),
		(Stop::Damaged, "damaged"),
	] {
		assert_eq!(stop.wire(), wire);
		assert_eq!(Stop::of_wire(wire), Some(stop));
	}
	assert_eq!(Stop::of_wire("alarm"), None);
	assert_eq!(Stop::stored("alarm"), Stop::Unverified);
	assert_eq!(Stop::stored("gone-fishing"), Stop::Unverified);
}

#[test]
fn only_a_server_image_this_build_does_not_approve_prompts_an_update() {
	assert!(Stop::Outdated.prompts_update());
	assert!(!Stop::Unverified.prompts_update());
	assert!(!Stop::Damaged.prompts_update());
}

#[test]
fn both_verification_failures_stop_fast_mode_fully_and_keep_their_reason_for_the_toast(
) {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let device = Device::new();
		let steps = Steps::new(None);
		let process = Process::start(Phone::new(&device, &steps));
		let kill_switch = process.kill_switch();
		assert!(kill_switch.fire_on(stop));
		assert_eq!(
			device.effects(),
			[
				"unregister distributor relay-a",
				"cancel jobs",
				"schedule orphan cleanup",
				"leave relay",
				"attempt",
			]
		);
		assert_eq!(process.ledger.instance(), None);
		assert_eq!(process.ledger.every_token(), Default::default());
		assert_eq!(process.ledger.take_stop().unwrap(), Some(stop));
		assert_eq!(process.ledger.orphaned_records(), Default::default());
		crate::test_support::ready_now(
			registrar(&process, &kill_switch).delete_orphans(),
		);
		assert!(device.grindr.live_tokens().is_empty());
		assert_eq!(process.ledger.orphans(), None);
	}
}

#[test]
fn a_verification_failure_with_nothing_paired_leaves_nothing_to_resume() {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let device = Device::unpaired();
		let steps = Steps::new(None);
		let process = Process::start(Phone::new(&device, &steps));
		let kill_switch = process.kill_switch();
		assert!(kill_switch.fire_on(stop));
		kill_switch.settled();
		assert!(device.effects().is_empty(), "{stop:?}");
		assert_eq!(process.ledger.unfinished_stop(), None, "{stop:?}");
	}
}

#[test]
fn a_failed_check_sends_the_server_nothing_while_its_stop_is_unfinished_not_even_an_unenroll_queued_before_it(
) {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let device = Device::new();
		let steps = Steps::new(None);
		let process =
			Process::start(Phone::failing(&device, &steps, |effect| {
				effect == "leave relay"
			}));
		let kill_switch = process.kill_switch();
		process.ledger.queue_unenroll(&other_record()).unwrap();
		assert!(kill_switch.fire_on(stop));
		assert!(kill_switch.unfinished(), "{stop:?}");
		assert_eq!(
			crate::test_support::ready_now(
				registrar(&process, &kill_switch).delete_orphans()
			),
			RelayOutcome::Done,
			"{stop:?}"
		);
		assert_eq!(
			unenroll_job(&process, &kill_switch),
			RelayOutcome::Failed,
			"{stop:?}"
		);
		assert!(device.server_calls().is_empty(), "{stop:?}");
		assert_eq!(
			process.ledger.orphaned_records(),
			[other_record()].into(),
			"{stop:?}"
		);
	}
}

#[test]
fn no_unenroll_reaches_the_server_that_failed_its_check_even_before_the_next_start_has_run(
) {
	for fire in [Fire::Unverified, Fire::Outdated] {
		for step in 2..=steps_of(fire) {
			let label = format!("{fire:?} killed before step {step}");
			let device = killed(fire, step);
			let steps = Steps::new(None);
			let job = Process::start(Phone::failing(&device, &steps, |_| true));
			let kill_switch = job.kill_switch();
			unenroll_job(&job, &kill_switch);
			assert!(device.server_calls().is_empty(), "{label}");
			assert_eq!(
				job.ledger.orphaned_records(),
				[other_record()].into(),
				"{label}"
			);
		}
	}
}

#[test]
fn a_stop_already_finished_leaves_a_pairing_made_after_it_alone() {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let device = Device::new();
		let steps = Steps::new(None);
		let process = Process::start(Phone::new(&device, &steps));
		let kill_switch = process.kill_switch();
		assert!(kill_switch.fire_on(stop));
		process
			.ledger
			.commit(&RelayCommitment {
				instance: "relay-a".to_owned(),
				relay_key_hex: REFERENCE_PUBLIC.to_owned(),
				profile_id: PROFILE.to_owned(),
				fcm_token: Some(OLD.to_owned()),
				to: None,
				p256dh: P256DH.to_owned(),
				credential: Credential::Auth(AUTH_SECRET.to_owned()),
				resync_ts: NOW,
			})
			.unwrap();
		device.effects.borrow_mut().clear();
		assert!(kill_switch.settled(), "{stop:?}");
		assert!(device.effects().is_empty(), "{stop:?}");
		assert_eq!(
			process.ledger.instance().as_deref(),
			Some("relay-a"),
			"{stop:?}"
		);
	}
}

fn stopped_by<'d>(
	device: &'d Device,
	steps: &'d Steps,
	stop: Stop,
	fails: impl Fn(&str) -> bool + 'static,
) -> Process<'d> {
	let process = Process::start(Phone::failing(device, steps, fails));
	process.kill_switch().fire_on(stop);
	process
}

fn once(failing: &'static str) -> impl Fn(&str) -> bool + 'static {
	let left = std::cell::Cell::new(1);
	move |effect| {
		if effect == failing && left.get() > 0 {
			left.set(left.get() - 1);
			return true;
		}
		false
	}
}

#[test]
fn a_stop_whose_finish_throws_once_is_finished_by_whatever_runs_next_which_reaches_no_server(
) {
	for stop in [Stop::Unverified, Stop::Outdated] {
		for failing in EFFECTS {
			for (name, run) in TRIGGERS {
				let label =
					format!("{stop:?}: {failing} fails once, then {name}");
				let device = Device::new();
				let steps = Steps::new(None);
				let process = stopped_by(&device, &steps, stop, once(failing));
				let kill_switch = process.kill_switch();
				assert!(kill_switch.unfinished(), "{label}");
				assert_eq!(process.phone.unfinished(), [failing], "{label}");
				run(&process, &kill_switch);
				assert_unused(&device, &label);
				kill_switch.settled();
				assert_stopped(&process, &kill_switch, stop, &label);
			}
		}
	}
}

#[test]
fn a_stop_whose_finish_throws_once_is_finished_by_the_trigger_itself_where_that_only_tries_to_finish_it(
) {
	for stop in [Stop::Unverified, Stop::Outdated] {
		for name in [
			"check",
			"app open",
			"background refresh",
			"setup keys",
			"setup enroll",
			"lookup",
			"register job",
		] {
			let device = Device::new();
			let steps = Steps::new(None);
			let process = stopped_by(
				&device,
				&steps,
				stop,
				once("unregister distributor"),
			);
			let kill_switch = process.kill_switch();
			trigger(name)(&process, &kill_switch);
			assert!(!kill_switch.unfinished(), "{stop:?} {name}");
			assert_eq!(process.ledger.instance(), None, "{stop:?} {name}");
		}
	}
}

#[test]
fn a_stop_whose_finish_always_throws_leaves_the_server_unreachable_through_every_path(
) {
	for stop in [Stop::Unverified, Stop::Outdated] {
		for failing in EFFECTS {
			let device = Device::new();
			let steps = Steps::new(None);
			let process = stopped_by(&device, &steps, stop, move |effect| {
				effect == failing
			});
			let kill_switch = process.kill_switch();
			for round in 1..=3 {
				for (name, run) in TRIGGERS {
					let label = format!(
						"{stop:?}: {failing} always fails, round {round}, {name}"
					);
					run(&process, &kill_switch);
					assert_unused(&device, &label);
					assert!(kill_switch.unfinished(), "{label}");
				}
			}
			assert_eq!(
				process.ledger.target().filter(|_| kill_switch.settled()),
				None,
				"{stop:?} {failing}"
			);
		}
	}
}

#[test]
fn every_start_and_job_tries_again_and_says_so_when_it_fails() {
	for stop in [Stop::Unverified, Stop::Outdated] {
		for failing in EFFECTS {
			let label = format!("{stop:?} {failing}");
			let device = Device::new();
			let steps = Steps::new(None);
			let first = stopped_by(&device, &steps, stop, move |effect| {
				effect == failing
			});
			assert_eq!(first.phone.unfinished(), [failing], "{label}");
			for start in 1..=3 {
				let restarted = Process::start(Phone::failing(
					&device,
					&steps,
					move |effect| effect == failing,
				));
				assert!(
					!restarted.kill_switch().settled(),
					"{label}, start {start}"
				);
				assert_eq!(
					restarted.phone.unfinished(),
					[failing],
					"{label}, start {start}"
				);
			}
			let recovered = Process::start(Phone::new(&device, &steps));
			let kill_switch = recovered.kill_switch();
			assert!(kill_switch.settled(), "{label}");
			assert!(recovered.phone.unfinished().is_empty(), "{label}");
			assert_stopped(&recovered, &kill_switch, stop, &label);
		}
	}
}

#[test]
fn a_failed_check_whose_stop_throws_reaches_no_server_either_and_is_finished_later(
) {
	for stop in [Stop::Unverified, Stop::Outdated] {
		for failing in EFFECTS {
			let label = format!("{stop:?} {failing}");
			let device = Device::new();
			let steps = Steps::new(None);
			let process = Process::start(Phone::failing(
				&device,
				&steps,
				move |effect| effect == failing,
			));
			let kill_switch = process.kill_switch();
			kill_switch.fire_on(stop);
			for (name, run) in TRIGGERS {
				run(&process, &kill_switch);
				assert_unused(&device, &format!("{label}, {name}"));
			}
			let recovered = Process::start(Phone::new(&device, &steps));
			assert!(recovered.kill_switch().settled(), "{label}");
			assert_eq!(recovered.ledger.instance(), None, "{label}");
			assert_eq!(
				recovered.ledger.take_stop().unwrap(),
				Some(stop),
				"{label}"
			);
		}
	}
}

#[test]
fn every_call_is_refused_while_a_stop_is_unfinished_and_let_through_otherwise()
{
	for stop in [Stop::Unverified, Stop::Outdated] {
		for call in ServerCall::ALL {
			let open = Device::new();
			let steps = Steps::new(None);
			let process = Process::start(Phone::new(&open, &steps));
			let kill_switch = process.kill_switch();
			assert_eq!(
				StopGate::new(&kill_switch).admit(call),
				Admission::Open(call)
			);
			let device = Device::new();
			let process = stopped_by(&device, &steps, stop, |effect| {
				effect == "unregister distributor"
			});
			let kill_switch = process.kill_switch();
			assert_eq!(
				StopGate::new(&kill_switch).admit(call),
				Admission::Refused(call),
				"{stop:?} {call:?}"
			);
		}
	}
}

#[test]
fn a_call_that_finishes_the_stop_itself_is_still_refused_and_the_next_one_goes_through(
) {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let device = Device::new();
		let steps = Steps::new(None);
		let process =
			stopped_by(&device, &steps, stop, once("unregister distributor"));
		let kill_switch = process.kill_switch();
		let gate = StopGate::new(&kill_switch);
		assert_eq!(
			gate.admit(ServerCall::Keys),
			Admission::Refused(ServerCall::Keys),
			"{stop:?}"
		);
		assert!(!kill_switch.unfinished(), "{stop:?}");
		assert_eq!(
			gate.admit(ServerCall::Keys),
			Admission::Open(ServerCall::Keys),
			"{stop:?}"
		);
	}
}

#[test]
fn a_check_that_cannot_finish_the_stop_comes_back_later_without_waiting_around()
{
	for stop in [Stop::Unverified, Stop::Outdated] {
		let device = Device::new();
		let steps = Steps::new(None);
		let process = stopped_by(&device, &steps, stop, |effect| {
			effect == "unregister distributor"
		});
		let kill_switch = process.kill_switch();
		assert_eq!(
			Maintenance::new(&kill_switch).start_check(CheckTrigger::Scheduled),
			CheckStart::Skip(Upkeep::Retry),
			"{stop:?}"
		);
		assert!(!process.ledger.check_put_off(), "{stop:?}");
	}
}

#[test]
fn a_finish_that_fails_before_the_pairing_is_forgotten_leaves_it_paired_but_unusable(
) {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let device = Device::new();
		let steps = Steps::new(None);
		let process = stopped_by(&device, &steps, stop, |effect| {
			effect == "unregister distributor"
		});
		let kill_switch = process.kill_switch();
		assert_eq!(
			process.ledger.instance().as_deref(),
			Some("relay-a"),
			"{stop:?}"
		);
		assert_eq!(
			check(&process, &kill_switch, CheckTrigger::Scheduled),
			Upkeep::Retry,
			"{stop:?}"
		);
		assert_eq!(
			crate::test_support::ready_now(
				registrar(&process, &kill_switch).register()
			),
			RelayOutcome::Failed,
			"{stop:?}"
		);
		assert!(
			!process
				.ledger
				.accept_resync("relay-a", NOW + 10, "id:rotated")
				.unwrap(),
			"{stop:?}"
		);
		assert!(process.ledger.stopping(), "{stop:?}");
		assert_eq!(
			device.grindr.live_tokens().into_iter().collect::<Vec<_>>(),
			[OLD],
			"{stop:?}"
		);
		assert_unused(&device, &format!("{stop:?} paired but unusable"));
	}
}

#[test]
fn tokens_can_still_be_deleted_at_grindr_while_a_stop_is_unfinished() {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let device = Device::new();
		let steps = Steps::new(None);
		let process = stopped_by(&device, &steps, stop, |effect| {
			effect == "schedule orphan cleanup"
		});
		let kill_switch = process.kill_switch();
		assert_eq!(
			crate::test_support::ready_now(
				registrar(&process, &kill_switch).delete_orphans()
			),
			RelayOutcome::Done,
			"{stop:?}"
		);
		assert!(device.grindr.live_tokens().is_empty(), "{stop:?}");
		assert!(kill_switch.unfinished(), "{stop:?}");
	}
}

#[derive(Clone, Copy, Debug)]
enum Fire {
	Unverified,
	Outdated,
}

impl Fire {
	const ALL: [Fire; 2] = [Fire::Unverified, Fire::Outdated];

	fn stop(self) -> Stop {
		match self {
			Fire::Unverified => Stop::Unverified,
			Fire::Outdated => Stop::Outdated,
		}
	}

	fn fire(self, kill_switch: &Switch<'_, '_>) -> bool {
		match self {
			Fire::Unverified => kill_switch.fire_on(Stop::Unverified),
			Fire::Outdated => kill_switch.fire_on(Stop::Outdated),
		}
	}
}

fn crash_device() -> Device {
	let device = Device::new();
	Ledger::new(&device.store, || NOW)
		.queue_unenroll(&other_record())
		.unwrap();
	device
}

fn steps_of(fire: Fire) -> usize {
	let device = crash_device();
	let steps = Steps::new(None);
	let process = Process::start(Phone::new(&device, &steps));
	fire.fire(&process.kill_switch());
	steps.taken()
}

fn killed(fire: Fire, step: usize) -> Device {
	let device = crash_device();
	let steps = Steps::new(Some(step));
	let finished = survives(|| {
		let process = Process::start(Phone::new(&device, &steps));
		fire.fire(&process.kill_switch());
	});
	assert!(!finished, "{fire:?} was not killed before step {step}");
	device
}

fn assert_crash_stopped(device: &Device, fire: Fire, label: &str) {
	let steps = Steps::new(None);
	let after = Process::start(Phone::new(device, &steps));
	let kill_switch = after.kill_switch();
	crate::test_support::ready_now(
		registrar(&after, &kill_switch).delete_orphans(),
	);
	assert_eq!(after.ledger.instance(), None, "{label}");
	assert_eq!(after.ledger.relay_key(), None, "{label}");
	assert_eq!(after.ledger.fcm_token(), None, "{label}");
	assert_eq!(after.ledger.unfinished_stop(), None, "{label}");
	assert!(device.grindr.live_tokens().is_empty(), "{label}");
	assert_eq!(after.ledger.orphans(), None, "{label}");
	for effect in [
		"unregister distributor relay-a",
		"cancel jobs",
		"leave relay",
	] {
		assert!(
			device.effects().iter().any(|done| done == effect),
			"{label}: {effect}"
		);
	}
	assert_eq!(
		crate::test_support::ready_now(
			registrar(&after, &kill_switch).register()
		),
		RelayOutcome::Unpaired,
		"{label}"
	);
	assert_eq!(
		after.ledger.orphaned_records(),
		[other_record()].into(),
		"{label}"
	);
	assert_eq!(
		after.ledger.take_stop().unwrap(),
		Some(fire.stop()),
		"{label}"
	);
}

#[test]
fn a_stop_that_is_never_interrupted_stops_the_pairing() {
	for fire in Fire::ALL {
		let device = crash_device();
		let steps = Steps::new(None);
		let process = Process::start(Phone::new(&device, &steps));
		assert!(fire.fire(&process.kill_switch()));
		assert_crash_stopped(&device, fire, &format!("{fire:?} uninterrupted"));
	}
}

#[test]
fn recording_why_durably_is_the_first_thing_that_happens() {
	for fire in Fire::ALL {
		let device = killed(fire, 2);
		assert!(device.effects().is_empty(), "{fire:?}");
		let steps = Steps::new(None);
		let recorded = Process::start(Phone::new(&device, &steps));
		assert_eq!(
			recorded.ledger.instance().as_deref(),
			Some("relay-a"),
			"{fire:?}"
		);
		assert_eq!(
			device.grindr.live_tokens().into_iter().collect::<Vec<_>>(),
			[OLD]
		);
		assert_eq!(
			recorded.ledger.unfinished_stop(),
			Some(fire.stop()),
			"{fire:?}"
		);
	}
}

#[test]
fn the_next_start_finishes_a_stop_killed_at_any_step_after_its_record() {
	for fire in Fire::ALL {
		let steps = steps_of(fire);
		assert!(steps >= 8, "{fire:?} has only {steps} steps");
		for step in 2..=steps {
			let device = killed(fire, step);
			let restarted = Steps::new(None);
			Process::start(Phone::new(&device, &restarted))
				.kill_switch()
				.settled();
			assert_crash_stopped(
				&device,
				fire,
				&format!("{fire:?} killed before step {step}"),
			);
		}
	}
}

#[test]
fn a_wake_is_refused_at_every_step_of_a_stop_a_killed_process_left_unfinished()
{
	for fire in Fire::ALL {
		for step in 2..=steps_of(fire) {
			let label = format!("{fire:?} killed before step {step}");
			let device = killed(fire, step);
			let restarted = Steps::new(None);
			let process =
				Process::start(Phone::failing(&device, &restarted, |_| true));
			assert_eq!(
				process.ledger.unfinished_stop(),
				Some(fire.stop()),
				"{label}"
			);
			assert!(process.ledger.stopping(), "{label}");
			assert!(
				!process
					.ledger
					.accept_resync("relay-a", NOW + 10, "id:rotated")
					.unwrap(),
				"{label}"
			);
		}
	}
}

#[test]
fn a_finish_that_keeps_failing_keeps_one_retry_due_fifteen_minutes_after_the_latest_failure(
) {
	assert_eq!(STOP_RETRY_SECONDS, 15 * 60);
	for stop in [Stop::Unverified, Stop::Outdated] {
		let device = Device::new();
		let steps = Steps::new(None);
		let process = stopped_by(&device, &steps, stop, |effect| {
			effect == "unregister distributor"
		});
		let kill_switch = process.kill_switch();
		assert_eq!(
			process.ledger.stop_retry_due(),
			Some(NOW + STOP_RETRY_SECONDS),
			"{stop:?}"
		);
		for minute in 1..=3 {
			device.advance(60);
			assert_eq!(
				StopGate::new(&kill_switch).admit(ServerCall::Lookup),
				Admission::Refused(ServerCall::Lookup)
			);
			let due = NOW + minute * 60 + STOP_RETRY_SECONDS;
			assert_eq!(
				process.ledger.stop_retry_due(),
				Some(due),
				"{stop:?} {minute}"
			);
			assert_eq!(*process.phone.scheduled_retry.borrow(), Some(due));
		}
		assert_eq!(process.phone.unfinished().len(), 4, "{stop:?}");

		let restarted = Process::start(Phone::new(&device, &steps));
		assert_eq!(
			restarted.ledger.stop_retry_due(),
			Some(NOW + 3 * 60 + STOP_RETRY_SECONDS),
			"{stop:?}"
		);
		assert!(restarted.kill_switch().settled(), "{stop:?}");
		assert_eq!(restarted.ledger.stop_retry_due(), None, "{stop:?}");
	}
}

#[test]
fn a_broken_helper_note_stops_a_delegated_pairing_and_queues_no_unenroll() {
	let device = Device::unpaired();
	let steps = Steps::new(None);
	let process = Process::start(Phone::new(&device, &steps));
	process
		.ledger
		.commit(&RelayCommitment {
			instance: "relay-a".to_owned(),
			relay_key_hex: REFERENCE_PUBLIC.to_owned(),
			profile_id: PROFILE.to_owned(),
			fcm_token: Some(OLD.to_owned()),
			to: None,
			p256dh: P256DH.to_owned(),
			credential: Credential::AppKey(AUTH_SECRET.to_owned()),
			resync_ts: NOW,
		})
		.unwrap();
	process.ledger.record_registered(OLD).unwrap();
	assert!(process.kill_switch().fire_on(Stop::Unverified));
	assert_eq!(process.ledger.instance(), None);
	assert_eq!(process.ledger.orphaned_records(), Default::default());
	assert_eq!(
		process.ledger.orphans().map(|orphans| orphans.tokens),
		Some([OLD.to_owned()].into())
	);
	assert_eq!(process.ledger.take_stop().unwrap(), Some(Stop::Unverified));
}

#[test]
fn a_stop_whose_forget_did_not_take_stays_unfinished_and_is_retried() {
	for (name, block) in [
		("refused", Device::refuse as fn(&Device, &str)),
		("ignored", Device::ignore as fn(&Device, &str)),
	] {
		let device = Device::new();
		block(&device, "instance");
		let steps = Steps::new(None);
		let process = Process::start(Phone::new(&device, &steps));
		let kill_switch = process.kill_switch();
		assert!(kill_switch.fire_on(Stop::Unverified), "{name}");
		assert!(kill_switch.unfinished(), "{name}");
		assert_eq!(process.phone.unfinished(), ["unwritten"], "{name}");
		assert!(process.ledger.stop_retry_due().is_some(), "{name}");
		assert_eq!(
			process.ledger.instance().as_deref(),
			Some("relay-a"),
			"{name}"
		);
		device.store.refused.borrow_mut().clear();
		device.store.ignored.borrow_mut().clear();
		assert!(kill_switch.settled(), "{name}");
		assert_eq!(process.ledger.instance(), None, "{name}");
	}
}

#[test]
fn a_stop_neither_recorded_nor_finished_rides_on_its_retry_which_finishes_it() {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let device = Device::new();
		device.refuse("unfinished_stop");
		let steps = Steps::new(None);
		let process =
			Process::start(Phone::failing(&device, &steps, |effect| {
				effect == "unregister distributor"
			}));
		assert!(process.kill_switch().fire_on(stop));
		assert_eq!(*process.phone.retried_stop.borrow(), Some(stop));
		assert_eq!(
			process.ledger.instance().as_deref(),
			Some("relay-a"),
			"{stop:?}"
		);

		device.store.refused.borrow_mut().clear();
		let next = Process::start(Phone::new(&device, &steps));
		assert!(next.kill_switch().retried(Some(stop)), "{stop:?}");
		assert_eq!(next.ledger.instance(), None, "{stop:?}");
		assert_eq!(next.ledger.take_stop().unwrap(), Some(stop));
	}
}

#[test]
fn a_stop_that_could_not_be_recorded_still_forgets_the_pairing_with_its_reason_and_queues_no_unenroll(
) {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let device = Device::new();
		device.refuse("unfinished_stop");
		let steps = Steps::new(None);
		let process = Process::start(Phone::new(&device, &steps));
		assert!(process.kill_switch().fire_on(stop));
		assert_eq!(*process.phone.retried_stop.borrow(), Some(stop));
		assert_eq!(process.ledger.instance(), None, "{stop:?}");
		assert_eq!(
			process.ledger.orphaned_records(),
			Default::default(),
			"{stop:?}"
		);
		assert_eq!(process.ledger.take_stop().unwrap(), Some(stop));
	}
}

#[test]
fn a_stop_neither_recorded_nor_finished_keeps_this_process_off_the_server_until_it_is(
) {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let device = Device::new();
		device.refuse("unfinished_stop");
		let steps = Steps::new(None);
		let failing = std::rc::Rc::new(std::cell::Cell::new(true));
		let fails = std::rc::Rc::clone(&failing);
		let process =
			Process::start(Phone::failing(&device, &steps, move |effect| {
				fails.get() && effect == "unregister distributor"
			}));
		let kill_switch = process.kill_switch();
		process.ledger.queue_unenroll(&other_record()).unwrap();
		assert!(kill_switch.fire_on(stop));
		assert!(!process.ledger.stopping(), "{stop:?}");
		assert!(kill_switch.unfinished(), "{stop:?}");
		assert!(!process.server_call(&kill_switch, ServerCall::Lookup));
		assert_eq!(
			unenroll_job(&process, &kill_switch),
			RelayOutcome::Failed,
			"{stop:?}"
		);
		assert!(device.server_calls().is_empty(), "{stop:?}");
		assert_eq!(
			process.ledger.orphaned_records(),
			[other_record()].into(),
			"{stop:?}"
		);

		device.store.refused.borrow_mut().clear();
		failing.set(false);
		assert!(kill_switch.settled(), "{stop:?}");
		assert_eq!(process.ledger.instance(), None, "{stop:?}");
		assert!(!kill_switch.unfinished(), "{stop:?}");
		assert!(process.server_call(&kill_switch, ServerCall::Lookup));
	}
}

#[test]
fn a_stop_that_forgot_the_pairing_but_failed_after_finishes_its_remaining_steps_once_recorded(
) {
	let device = Device::new();
	device.refuse("unfinished_stop");
	let steps = Steps::new(None);
	let failing = std::rc::Rc::new(std::cell::Cell::new(true));
	let fails = std::rc::Rc::clone(&failing);
	let process =
		Process::start(Phone::failing(&device, &steps, move |effect| {
			fails.get() && effect == "cancel jobs"
		}));
	let kill_switch = process.kill_switch();
	assert!(kill_switch.fire_on(Stop::Unverified));
	assert_eq!(process.ledger.instance(), None);
	assert!(kill_switch.unfinished());
	assert!(!device.effects().contains(&"leave relay".to_owned()));

	device.store.refused.borrow_mut().clear();
	failing.set(false);
	assert!(kill_switch.settled());
	assert!(!kill_switch.unfinished());
	let effects = device.effects();
	assert!(effects.contains(&"cancel jobs".to_owned()), "{effects:?}");
	assert!(effects.contains(&"leave relay".to_owned()), "{effects:?}");
	assert_eq!(process.ledger.unfinished_stop(), None);
}

#[test]
fn a_pending_stop_is_cleared_only_by_recording_that_same_stop() {
	let pending = PendingStop::none();
	*pending.stop() = Some(Stop::Outdated);
	pending.recorded(Stop::Unverified);
	assert_eq!(*pending.stop(), Some(Stop::Outdated));
	pending.recorded(Stop::Outdated);
	assert_eq!(*pending.stop(), None);
}

struct CommitsMeanwhile<'d> {
	device: &'d Device,
	committed: std::cell::Cell<bool>,
}

impl super::Shutdown for CommitsMeanwhile<'_> {
	type Failure = crate::ledger::Unwritten;

	fn abort_setup(&self) -> Result<(), Self::Failure> {
		Ok(())
	}

	fn cancel_jobs(&self) -> Result<(), Self::Failure> {
		Ok(())
	}

	fn unregister_distributor(
		&self,
		_instance: &str,
	) -> Result<(), Self::Failure> {
		if !self.committed.replace(true) {
			Ledger::new(&self.device.store, || NOW).commit(
				&RelayCommitment {
					instance: "relay-b".to_owned(),
					relay_key_hex: REFERENCE_PUBLIC.to_owned(),
					profile_id: PROFILE.to_owned(),
					fcm_token: Some("id:new".to_owned()),
					to: None,
					p256dh: crate::test_support::OTHER_P256DH.to_owned(),
					credential: Credential::Auth(AUTH_SECRET.to_owned()),
					resync_ts: NOW,
				},
			)?;
		}
		Ok(())
	}

	fn schedule_orphan_cleanup(&self) -> Result<(), Self::Failure> {
		Ok(())
	}

	fn leave_relay(&self) -> Result<(), Self::Failure> {
		Ok(())
	}

	fn delete_orphans_promptly(&self) -> Result<(), Self::Failure> {
		Ok(())
	}

	fn schedule_stop_retry(&self, _retry: super::StopRetry<Self::Failure>) {}
}

#[test]
fn a_pairing_committed_while_another_finishes_the_stop_ends_as_stopped_queues_nothing_and_tells_the_stop_once(
) {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let device = Device::new();
		let ledger = Ledger::new(&device.store, || NOW);
		ledger.begin_stop(stop).unwrap();
		let shutdown = CommitsMeanwhile {
			device: &device,
			committed: std::cell::Cell::new(false),
		};
		let kill_switch = KillSwitch::isolated(&ledger, &shutdown);
		assert!(kill_switch.settled(), "{stop:?}");
		assert!(shutdown.committed.get(), "{stop:?}");
		assert_eq!(ledger.instance(), None, "{stop:?}");
		assert!(!ledger.stopping(), "{stop:?}");
		assert_eq!(ledger.orphaned_records(), Default::default(), "{stop:?}");
		assert_eq!(ledger.take_stop().unwrap(), Some(stop));
		assert_eq!(ledger.take_stop().unwrap(), None, "{stop:?}");
	}
}

#[test]
fn a_stop_not_yet_told_outlives_forgetting_a_pairing_set_up_after_it_and_is_told_once(
) {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let device = Device::new();
		let steps = Steps::new(None);
		let process = Process::start(Phone::new(&device, &steps));
		assert!(process.kill_switch().fire_on(stop));
		process
			.ledger
			.commit(&RelayCommitment {
				instance: "relay-b".to_owned(),
				relay_key_hex: REFERENCE_PUBLIC.to_owned(),
				profile_id: PROFILE.to_owned(),
				fcm_token: Some("id:new".to_owned()),
				to: None,
				p256dh: crate::test_support::OTHER_P256DH.to_owned(),
				credential: Credential::Auth(AUTH_SECRET.to_owned()),
				resync_ts: NOW,
			})
			.unwrap();
		assert!(process.ledger.instance().is_some(), "{stop:?}");
		process.ledger.forget(None).unwrap();
		assert_eq!(process.ledger.instance(), None, "{stop:?}");
		assert_eq!(process.ledger.take_stop().unwrap(), Some(stop));
		assert_eq!(process.ledger.take_stop().unwrap(), None, "{stop:?}");
	}
}

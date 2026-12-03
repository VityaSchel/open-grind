use std::collections::{BTreeMap, BTreeSet};

use super::{
	Committing, Edit, Enrollment, RelayBreak, RelayCommitment, RelayRecord,
	RelayTarget,
};
use crate::credential::Credential;
use crate::relay_key::RelayKey;
use crate::resync_ts::RESYNC_SKEW_SECONDS;
use crate::stop::Stop;
use crate::test_support::{
	other_record, record, set, small_key, text, Pairing, PairingBench, Stored,
	AUTH_SECRET, DAY, DEVICE_TOKEN, NOW, OTHER_P256DH, OTHER_PROFILE, P256DH,
	PROFILE, REFERENCE_PUBLIC, SMALL_PUBLIC,
};

const APP_KEY_SECRET: &str = "q1Zk3sV0dW8yQm5hR2xpYQ";

fn enrolled() -> Enrollment {
	Enrollment {
		to: Some(DEVICE_TOKEN.to_owned()),
		p256dh: P256DH.to_owned(),
		credential: Credential::Auth(AUTH_SECRET.to_owned()),
	}
}

fn delegated_commitment() -> RelayCommitment {
	RelayCommitment {
		instance: "relay-a".to_owned(),
		relay_key_hex: REFERENCE_PUBLIC.to_owned(),
		profile_id: PROFILE.to_owned(),
		fcm_token: Some("id:t1".to_owned()),
		to: None,
		p256dh: P256DH.to_owned(),
		credential: Credential::AppKey(APP_KEY_SECRET.to_owned()),
		resync_ts: NOW,
	}
}

#[test]
fn a_break_meant_for_a_superseded_instance_leaves_the_new_pairing_working() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair(Pairing {
		instance: "relay-a",
		key: REFERENCE_PUBLIC,
		..Pairing::default()
	});
	bench.pair(Pairing {
		instance: "relay-b",
		key: SMALL_PUBLIC,
		..Pairing::default()
	});
	ledger
		.mark_broken(
			RelayBreak::RelayKeyChanged,
			"relay-a",
			Some(REFERENCE_PUBLIC),
		)
		.unwrap();
	ledger
		.mark_broken(RelayBreak::EndpointChanged, "relay-a", None)
		.unwrap();
	ledger
		.mark_broken(RelayBreak::Unregistered, "relay-a", None)
		.unwrap();
	assert_eq!(ledger.broken(), None);
}

#[test]
fn a_relay_key_change_breaks_the_pairing_only_while_the_checked_key_is_still_pinned(
) {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair(Pairing {
		key: SMALL_PUBLIC,
		..Pairing::default()
	});
	ledger
		.mark_broken(
			RelayBreak::RelayKeyChanged,
			"relay-a",
			Some(REFERENCE_PUBLIC),
		)
		.unwrap();
	assert_eq!(ledger.broken(), None);
	let pinned = RelayKey::from_hex(SMALL_PUBLIC).unwrap().hex();
	ledger
		.mark_broken(RelayBreak::RelayKeyChanged, "relay-a", Some(&pinned))
		.unwrap();
	assert_eq!(ledger.broken(), Some(RelayBreak::RelayKeyChanged));
}

#[test]
fn the_first_recorded_break_wins() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_instance("relay-a");
	ledger
		.mark_broken(RelayBreak::EndpointChanged, "relay-a", None)
		.unwrap();
	ledger
		.mark_broken(RelayBreak::Unregistered, "relay-a", None)
		.unwrap();
	assert_eq!(ledger.broken(), Some(RelayBreak::EndpointChanged));
}

#[test]
fn a_break_needs_a_committed_pairing() {
	let bench = PairingBench::new();
	bench
		.ledger
		.mark_broken(RelayBreak::EndpointChanged, "relay-a", None)
		.unwrap();
	assert_eq!(bench.ledger.broken(), None);
	assert_eq!(bench.writes(), 0);
}

#[test]
fn an_unknown_stored_break_reads_as_unregistered() {
	let bench = PairingBench::new();
	bench
		.store()
		.values
		.borrow_mut()
		.insert("broken".to_owned(), text("gone-fishing"));
	assert_eq!(bench.ledger.broken(), Some(RelayBreak::Unregistered));
}

#[test]
fn break_reasons_keep_their_wire_names() {
	let wires = [
		(RelayBreak::EndpointChanged, "endpoint-changed"),
		(RelayBreak::Unregistered, "unregistered"),
		(RelayBreak::DistributorGone, "distributor-gone"),
		(RelayBreak::RelayKeyChanged, "relay-key-changed"),
		(RelayBreak::AccountChanged, "account-changed"),
		(RelayBreak::RecordGone, "record-gone"),
		(RelayBreak::CredentialRejected, "credential-rejected"),
	];
	for (reason, wire) in wires {
		assert_eq!(reason.wire(), wire);
		assert_eq!(RelayBreak::of_wire(wire), Some(reason));
	}
}

#[test]
fn a_future_dated_first_resync_blocks_later_token_rotations_only_for_the_skew_window(
) {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair(Pairing {
		token: "id:old",
		ts: NOW + 30 * DAY,
		..Pairing::default()
	});
	assert!(!ledger
		.accept_resync("relay-a", NOW + 10, "id:soon")
		.unwrap());
	assert!(ledger
		.accept_resync("relay-a", NOW + RESYNC_SKEW_SECONDS + 5, "id:new")
		.unwrap());
	assert_eq!(ledger.fcm_token().as_deref(), Some("id:new"));
}

#[test]
fn a_future_dated_accepted_resync_blocks_later_ones_only_for_the_skew_window() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:a");
	assert!(ledger
		.accept_resync("relay-a", NOW + 30 * DAY, "id:b")
		.unwrap());
	assert!(ledger
		.accept_resync("relay-a", NOW + RESYNC_SKEW_SECONDS + 5, "id:c")
		.unwrap());
	assert_eq!(ledger.fcm_token().as_deref(), Some("id:c"));
}

#[test]
fn an_older_or_repeated_resync_is_still_refused() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair(Pairing {
		token: "id:a",
		ts: NOW,
		..Pairing::default()
	});
	assert!(!ledger.accept_resync("relay-a", NOW - 5, "id:b").unwrap());
	assert!(!ledger.accept_resync("relay-a", NOW, "id:b").unwrap());
	assert_eq!(ledger.fcm_token().as_deref(), Some("id:a"));
}

#[test]
fn a_resync_for_an_instance_that_is_no_longer_committed_changes_nothing() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:a");
	bench.pair_token("relay-b", "id:b");
	assert!(!ledger.accept_resync("relay-a", NOW + 10, "id:a2").unwrap());
	assert_eq!(ledger.fcm_token().as_deref(), Some("id:b"));
}

#[test]
fn a_resync_that_rotates_a_registered_token_retires_it_for_deletion() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:a");
	ledger.record_registered("id:a").unwrap();
	assert!(ledger.accept_resync("relay-a", NOW + 10, "id:b").unwrap());
	assert_eq!(ledger.registered(), set(&[]));
	assert_eq!(ledger.pending_delete(), set(&["id:a"]));
	assert_eq!(ledger.every_token(), set(&["id:a", "id:b"]));
}

#[test]
fn a_resync_with_the_same_token_only_advances_the_timestamp() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:a");
	ledger.record_registered("id:a").unwrap();
	assert!(ledger.accept_resync("relay-a", NOW + 10, "id:a").unwrap());
	assert_eq!(ledger.registered(), set(&["id:a"]));
	assert_eq!(ledger.pending_delete(), set(&[]));
	assert!(!ledger.accept_resync("relay-a", NOW + 10, "id:a").unwrap());
}

#[test]
fn a_commit_names_the_instance_it_supersedes() {
	let bench = PairingBench::new();
	assert_eq!(bench.pair_instance("relay-a"), None);
	assert_eq!(bench.pair_instance("relay-a"), None);
	assert_eq!(bench.pair_instance("relay-b").as_deref(), Some("relay-a"));
}

#[test]
fn a_commit_retires_every_other_undeleted_token_and_starts_the_new_pairing_clean(
) {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:t0");
	ledger.record_registered("id:t0").unwrap();
	ledger.accept_resync("relay-a", NOW + 10, "id:t1").unwrap();
	ledger.record_registered("id:t1").unwrap();
	ledger.seen_before("ab").unwrap();
	ledger
		.mark_broken(RelayBreak::EndpointChanged, "relay-a", None)
		.unwrap();
	ledger.set_setup_instance(Some("relay-b")).unwrap();
	bench.pair_token("relay-b", "id:t2");
	assert_eq!(ledger.pending_delete(), set(&["id:t0", "id:t1"]));
	assert_eq!(ledger.registered(), set(&[]));
	assert_eq!(ledger.broken(), None);
	assert_eq!(ledger.setup_instance(), None);
	assert!(!ledger.seen_before("ab").unwrap());
	assert_eq!(ledger.fcm_token().as_deref(), Some("id:t2"));
}

#[test]
fn a_commit_keeps_a_token_it_pairs_again_out_of_the_deletions() {
	let bench = PairingBench::new();
	bench.pair_token("relay-a", "id:t0");
	bench.ledger.record_registered("id:t0").unwrap();
	bench.pair_token("relay-b", "id:t0");
	assert_eq!(bench.ledger.pending_delete(), set(&[]));
}

#[test]
fn a_commit_stores_the_pairing_under_the_names_existing_installs_read() {
	let bench = PairingBench::new();
	bench.pair(Pairing {
		key: REFERENCE_PUBLIC,
		token: "id:t0",
		ts: NOW + 30 * DAY,
		..Pairing::default()
	});
	assert_eq!(
		bench.values(),
		BTreeMap::from([
			("instance".to_owned(), text("relay-a")),
			("relay_key".to_owned(), text(REFERENCE_PUBLIC)),
			("profile_id".to_owned(), text(PROFILE)),
			("fcm_token".to_owned(), text("id:t0")),
			("pending_delete".to_owned(), Stored::Strings(set(&[]))),
			("to".to_owned(), text(DEVICE_TOKEN)),
			("p256dh".to_owned(), text(P256DH)),
			("auth".to_owned(), text(AUTH_SECRET)),
			(
				"last_resync_ts".to_owned(),
				Stored::Long(NOW + RESYNC_SKEW_SECONDS)
			),
		])
	);
}

#[test]
fn a_pairing_needs_both_an_instance_and_a_valid_relay_key() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	assert!(!ledger.paired());
	bench.pair(Pairing {
		key: "04ff",
		..Pairing::default()
	});
	assert!(!ledger.paired());
	bench.pair(Pairing {
		key: SMALL_PUBLIC,
		..Pairing::default()
	});
	assert!(ledger.paired());
	assert_eq!(ledger.relay_key(), RelayKey::from_hex(SMALL_PUBLIC));
	assert_eq!(ledger.profile_id().as_deref(), Some(PROFILE));
	assert_eq!(ledger.instance().as_deref(), Some("relay-a"));
}

#[test]
fn a_commit_stores_the_enrolled_triple_and_it_reads_back() {
	let bench = PairingBench::new();
	assert_eq!(bench.ledger.enrollment(), None);
	bench.pair_instance("relay-a");
	assert_eq!(bench.ledger.enrollment(), Some(enrolled()));
}

#[test]
fn an_enrollment_needs_the_p256dh_and_its_credential() {
	for missing in ["p256dh", "auth"] {
		let bench = PairingBench::new();
		bench.pair_instance("relay-a");
		bench.store().values.borrow_mut().remove(missing);
		assert_eq!(bench.ledger.enrollment(), None, "{missing}");
	}
}

#[test]
fn an_enrollment_without_a_destination_reads_back_without_one() {
	let bench = PairingBench::new();
	bench.pair_instance("relay-a");
	bench.store().values.borrow_mut().remove("to");
	assert_eq!(
		bench.ledger.enrollment(),
		Some(Enrollment {
			to: None,
			..enrolled()
		})
	);
}

#[test]
fn a_store_written_before_app_keys_reads_back_as_an_auth_enrollment() {
	let bench = PairingBench::new();
	bench.store().values.borrow_mut().extend([
		("to".to_owned(), text(DEVICE_TOKEN)),
		("p256dh".to_owned(), text(P256DH)),
		("auth".to_owned(), text(AUTH_SECRET)),
	]);
	assert_eq!(bench.ledger.enrollment(), Some(enrolled()));
}

#[test]
fn a_delegated_commit_stores_only_the_p256dh_and_the_app_key() {
	let bench = PairingBench::new();
	bench.ledger.commit(&delegated_commitment()).unwrap();
	let values = bench.values();
	assert_eq!(values.get("app_key"), Some(&text(APP_KEY_SECRET)));
	assert_eq!(values.get("p256dh"), Some(&text(P256DH)));
	for absent in ["to", "auth"] {
		assert!(!values.contains_key(absent), "{absent}");
	}
	assert_eq!(
		bench.ledger.enrollment(),
		Some(Enrollment {
			to: None,
			p256dh: P256DH.to_owned(),
			credential: Credential::AppKey(APP_KEY_SECRET.to_owned()),
		})
	);
}

#[test]
fn a_commit_replaces_the_other_credential_and_destination() {
	let bench = PairingBench::new();
	bench.ledger.commit(&delegated_commitment()).unwrap();
	bench.pair_instance("relay-a");
	assert!(!bench.values().contains_key("app_key"));
	assert_eq!(bench.ledger.enrollment(), Some(enrolled()));

	bench.ledger.commit(&delegated_commitment()).unwrap();
	assert!(!bench.values().contains_key("auth"));
	assert!(!bench.values().contains_key("to"));
}

#[test]
fn an_enrollment_holding_both_credentials_is_refused() {
	let bench = PairingBench::new();
	bench.pair_instance("relay-a");
	bench
		.store()
		.values
		.borrow_mut()
		.insert("app_key".to_owned(), text(APP_KEY_SECRET));
	assert_eq!(bench.ledger.enrollment(), None);
}

#[test]
fn forgetting_the_pairing_clears_the_enrollment() {
	for commit in [
		|bench: &PairingBench| {
			bench.pair_instance("relay-a");
		},
		|bench: &PairingBench| {
			bench.ledger.commit(&delegated_commitment()).unwrap();
		},
	] {
		let bench = PairingBench::new();
		commit(&bench);
		bench.ledger.forget(None).unwrap();
		assert_eq!(bench.ledger.enrollment(), None);
		for key in ["to", "p256dh", "auth", "app_key"] {
			assert!(!bench.values().contains_key(key), "{key}");
		}
	}
}

#[test]
fn debug_output_never_shows_either_secret() {
	let commitment = RelayCommitment {
		to: Some(DEVICE_TOKEN.to_owned()),
		credential: Credential::Auth(AUTH_SECRET.to_owned()),
		..delegated_commitment()
	};
	let shown = [
		format!("{commitment:?}"),
		format!("{:?}", delegated_commitment()),
		format!("{:?}", enrolled()),
		format!("{:?}", bench_enrollment_with_app_key()),
		format!("{:?}", Edit::put_string("auth", AUTH_SECRET)),
		format!("{:?}", Edit::put_string("app_key", APP_KEY_SECRET)),
	];
	for shown in shown {
		assert!(!shown.contains(AUTH_SECRET), "{shown}");
		assert!(!shown.contains(APP_KEY_SECRET), "{shown}");
	}
	assert!(format!("{commitment:?}").contains(DEVICE_TOKEN));
	assert!(format!("{:?}", enrolled()).contains(P256DH));
	assert!(format!("{:?}", Edit::put_string("to", DEVICE_TOKEN))
		.contains(DEVICE_TOKEN));
}

fn bench_enrollment_with_app_key() -> Option<Enrollment> {
	let bench = PairingBench::new();
	bench.ledger.commit(&delegated_commitment()).unwrap();
	bench.ledger.enrollment()
}

#[test]
fn setup_alternates_between_the_two_instances() {
	let bench = PairingBench::new();
	assert_eq!(bench.ledger.next_setup_instance(), "relay-a");
	bench.pair_instance("relay-a");
	assert_eq!(bench.ledger.next_setup_instance(), "relay-b");
	bench.pair_instance("relay-b");
	assert_eq!(bench.ledger.next_setup_instance(), "relay-a");
}

#[test]
fn clearing_a_setup_instance_that_was_never_set_writes_nothing() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	ledger.set_setup_instance(None).unwrap();
	assert_eq!(bench.writes(), 0);
	ledger.set_setup_instance(Some("relay-b")).unwrap();
	assert_eq!(ledger.setup_instance().as_deref(), Some("relay-b"));
	ledger.set_setup_instance(None).unwrap();
	assert_eq!(ledger.setup_instance(), None);
}

#[test]
fn a_signature_is_new_once_and_repeated_after_that() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_instance("relay-a");
	assert!(!ledger.seen_before("aa").unwrap());
	assert!(!ledger.seen_before("bb").unwrap());
	let writes = bench.writes();
	assert!(ledger.seen_before("aa").unwrap());
	assert_eq!(bench.writes(), writes);
	assert_eq!(bench.values().get("seen"), Some(&text("aa,bb")));
}

#[test]
fn a_registered_token_lands_in_registered_when_current_and_in_pending_delete_otherwise(
) {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:t1");
	ledger.record_registered("id:t1").unwrap();
	ledger.record_registered("id:t0").unwrap();
	assert_eq!(ledger.registered(), set(&["id:t1"]));
	assert_eq!(ledger.pending_delete(), set(&["id:t0"]));
}

#[test]
fn a_registration_without_a_pairing_is_not_recorded() {
	let bench = PairingBench::new();
	bench.ledger.record_registered("id:t1").unwrap();
	bench.ledger.record_deleted("id:t1").unwrap();
	assert_eq!(bench.writes(), 0);
}

#[test]
fn deleting_the_current_token_marks_it_deleted_until_a_registration_starts() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:t1");
	ledger.record_registered("id:t1").unwrap();
	ledger.record_deleted("id:t1").unwrap();
	assert_eq!(ledger.every_token(), set(&[]));
	ledger.registration_starting("id:other").unwrap();
	assert_eq!(ledger.every_token(), set(&[]));
	ledger.registration_starting("id:t1").unwrap();
	assert_eq!(ledger.every_token(), set(&["id:t1"]));
}

#[test]
fn deleting_a_retired_token_drops_it_from_the_deletions() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:t0");
	ledger.record_registered("id:t0").unwrap();
	bench.pair_token("relay-b", "id:t1");
	ledger.record_deleted("id:t0").unwrap();
	assert_eq!(ledger.pending_delete(), set(&[]));
	assert_eq!(ledger.every_token(), set(&["id:t1"]));
}

#[test]
fn orphans_from_the_same_profile_accumulate_across_forgets() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:t0");
	ledger.forget(None).unwrap();
	bench.pair_token("relay-b", "id:t1");
	assert!(ledger.forget(None).unwrap());
	assert_eq!(
		ledger.orphans().map(|orphans| orphans.tokens),
		Some(set(&["id:t0", "id:t1"]))
	);
	assert!(ledger.forget(None).unwrap());
	assert_eq!(
		ledger.orphans().map(|orphans| orphans.tokens),
		Some(set(&["id:t0", "id:t1"]))
	);
}

#[test]
fn orphans_from_another_profile_are_replaced() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair(Pairing {
		token: "id:t0",
		profile_id: OTHER_PROFILE,
		..Pairing::default()
	});
	ledger.forget(None).unwrap();
	bench.pair(Pairing {
		instance: "relay-b",
		token: "id:t1",
		profile_id: PROFILE,
		..Pairing::default()
	});
	ledger.forget(None).unwrap();
	let orphans = ledger.orphans().unwrap();
	assert_eq!(orphans.profile_id, PROFILE);
	assert_eq!(orphans.tokens, set(&["id:t1"]));
}

#[test]
fn a_token_registered_again_is_no_longer_an_orphan() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:t0");
	ledger.forget(None).unwrap();
	bench.pair_token("relay-b", "id:t0");
	ledger.record_registered("id:t0").unwrap();
	assert_eq!(ledger.orphans(), None);
	assert_eq!(ledger.registered(), set(&["id:t0"]));
	assert!(!bench.values().contains_key("orphaned_profile"));
}

#[test]
fn a_deleted_orphan_leaves_the_others_and_the_last_one_takes_the_profile_with_it(
) {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:t0");
	bench.pair_token("relay-b", "id:t1");
	ledger.forget(None).unwrap();
	ledger.orphan_deleted("id:t0").unwrap();
	assert_eq!(
		ledger.orphans().map(|orphans| orphans.tokens),
		Some(set(&["id:t1"]))
	);
	let writes = bench.writes();
	ledger.orphan_deleted("id:unknown").unwrap();
	assert_eq!(bench.writes(), writes);
	ledger.orphan_deleted("id:t1").unwrap();
	assert_eq!(ledger.orphans(), None);
	assert_eq!(bench.keys(), set(&["orphaned_records"]));
}

#[test]
fn dropping_orphans_clears_them_and_keeps_the_pairing() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:t0");
	ledger.forget(None).unwrap();
	bench.pair_token("relay-b", "id:t1");
	ledger.drop_orphans(Some(OTHER_PROFILE)).unwrap();
	assert_eq!(
		ledger.orphans().map(|orphans| orphans.tokens),
		Some(set(&["id:t0"]))
	);
	ledger.drop_orphans(None).unwrap();
	assert_eq!(ledger.orphans(), None);
	assert!(ledger.paired());
	let writes = bench.writes();
	ledger.drop_orphans(None).unwrap();
	assert_eq!(bench.writes(), writes);
}

#[test]
fn a_replaced_token_stays_tracked_although_its_registration_was_never_answered()
{
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:a");
	assert!(ledger.accept_resync("relay-a", NOW + 10, "id:b").unwrap());
	assert_eq!(ledger.pending_delete(), set(&["id:a"]));
	assert_eq!(ledger.every_token(), set(&["id:a", "id:b"]));
}

#[test]
fn a_token_that_comes_back_is_no_longer_up_for_deletion() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:a");
	ledger.record_registered("id:a").unwrap();
	ledger.accept_resync("relay-a", NOW + 10, "id:b").unwrap();
	ledger.accept_resync("relay-a", NOW + 20, "id:a").unwrap();
	assert_eq!(ledger.fcm_token().as_deref(), Some("id:a"));
	assert_eq!(ledger.pending_delete(), set(&["id:b"]));
}

#[test]
fn a_token_grindr_already_deleted_is_not_deleted_again_once_replaced() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:a");
	ledger.record_registered("id:a").unwrap();
	ledger.record_deleted("id:a").unwrap();
	ledger.accept_resync("relay-a", NOW + 10, "id:b").unwrap();
	assert_eq!(ledger.pending_delete(), set(&[]));
	assert_eq!(ledger.every_token(), set(&["id:b"]));
}

#[test]
fn a_pairing_being_torn_down_stays_so_until_it_ends_the_app_starts_again_or_a_new_one_begins(
) {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	ledger.retire().unwrap();
	assert!(!ledger.retiring());
	bench.pair_instance("relay-a");
	ledger.retire().unwrap();
	assert!(ledger.retiring());
	ledger.unretire().unwrap();
	assert!(!ledger.retiring());
	ledger.retire().unwrap();
	bench.pair_instance("relay-b");
	assert!(!ledger.retiring());
	ledger.retire().unwrap();
	ledger.forget(None).unwrap();
	assert!(!ledger.retiring());
}

#[test]
fn a_registration_is_due_until_its_token_is_registered_and_every_retired_one_is_deleted(
) {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	assert!(!ledger.registration_due());
	bench.pair_token("relay-a", "id:a");
	assert!(ledger.registration_due());
	ledger.record_registered("id:a").unwrap();
	assert!(!ledger.registration_due());
	ledger.accept_resync("relay-a", NOW + 10, "id:b").unwrap();
	ledger.record_registered("id:b").unwrap();
	assert!(ledger.registration_due());
	ledger.retire().unwrap();
	assert!(!ledger.registration_due());
	ledger.unretire().unwrap();
	ledger.record_deleted("id:a").unwrap();
	assert!(!ledger.registration_due());
}

fn assert_committed_only_to_its_own_pairing(
	other: impl Fn(RelayTarget) -> RelayTarget,
) {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:t0");
	let target = ledger.target().unwrap();
	let other = other(target.clone());
	assert!(!ledger.adopt_token(&other, "id:t1").unwrap(), "{other:?}");
	assert!(!ledger.serves(&other), "{other:?}");
	assert_eq!(ledger.fcm_token().as_deref(), Some("id:t0"));
	assert!(ledger.adopt_token(&target, "id:t1").unwrap());
	assert_eq!(ledger.fcm_token().as_deref(), Some("id:t1"));
}

#[test]
fn a_new_enrollment_is_committed_only_to_the_exact_pairing_it_was_made_for_by_instance(
) {
	assert_committed_only_to_its_own_pairing(|target| RelayTarget {
		instance: "relay-b".to_owned(),
		..target
	});
}

#[test]
fn a_new_enrollment_is_committed_only_to_the_exact_pairing_it_was_made_for_by_profile(
) {
	assert_committed_only_to_its_own_pairing(|target| RelayTarget {
		profile_id: OTHER_PROFILE.to_owned(),
		..target
	});
}

#[test]
fn a_new_enrollment_is_committed_only_to_the_exact_pairing_it_was_made_for_by_relay_key(
) {
	assert_committed_only_to_its_own_pairing(|target| RelayTarget {
		relay_key: small_key(),
		..target
	});
}

#[test]
fn a_new_enrollment_is_committed_only_to_the_exact_pairing_it_was_made_for_by_enrollment(
) {
	assert_committed_only_to_its_own_pairing(|target| RelayTarget {
		enrollment: Enrollment {
			p256dh: OTHER_P256DH.to_owned(),
			..target.enrollment.clone()
		},
		..target
	});
}

#[test]
fn a_new_enrollment_is_not_committed_to_a_pairing_that_ended_or_is_ending_meanwhile(
) {
	type End = fn(&PairingBench);
	let ends: [(&str, End); 5] = [
		("broken", |bench| {
			bench
				.ledger
				.mark_broken(RelayBreak::EndpointChanged, "relay-a", None)
				.unwrap()
		}),
		("retiring", |bench| bench.ledger.retire().unwrap()),
		("stopping unverified", |bench| {
			bench.ledger.begin_stop(Stop::Unverified).unwrap()
		}),
		("stopping outdated", |bench| {
			bench.ledger.begin_stop(Stop::Outdated).unwrap()
		}),
		("forgotten", |bench| {
			bench.ledger.forget(None).unwrap();
		}),
	];
	let bench = PairingBench::new();
	for (name, end) in ends {
		bench.pair_token("relay-a", "id:t0");
		let target = bench.ledger.target().expect(name);
		end(&bench);
		let token = bench.ledger.fcm_token();
		assert!(
			!bench.ledger.adopt_token(&target, "id:t1").unwrap(),
			"{name}"
		);
		assert_eq!(bench.ledger.fcm_token(), token, "{name}");
	}
}

#[test]
fn a_token_adopted_from_the_server_replaces_the_stored_one_once() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:t0");
	ledger.record_registered("id:t0").unwrap();
	let target = ledger.target().unwrap();
	assert!(!ledger.adopt_token(&target, "id:t0").unwrap());
	assert!(ledger.adopt_token(&target, "id:t1").unwrap());
	assert!(!ledger.adopt_token(&target, "id:t1").unwrap());
	assert_eq!(ledger.fcm_token().as_deref(), Some("id:t1"));
	assert_eq!(ledger.pending_delete(), set(&["id:t0"]));
}

#[test]
fn forgetting_after_a_failed_verification_keeps_no_credential_for_that_server()
{
	for stop in [Stop::Unverified, Stop::Outdated] {
		let bench = PairingBench::new();
		bench.pair_instance("relay-a");
		bench.ledger.forget(Some(stop)).unwrap();
		assert_eq!(
			bench.ledger.orphaned_records(),
			Default::default(),
			"{stop:?}"
		);
	}
}

#[test]
fn the_stop_notice_outlives_the_pairing_keeps_its_reason_and_is_shown_once() {
	let bench = PairingBench::new();
	for stop in [Stop::Unverified, Stop::Outdated] {
		bench.pair_instance("relay-a");
		let writes = bench.writes();
		bench.ledger.forget(Some(stop)).unwrap();
		assert_eq!(bench.writes() - writes, 1, "{stop:?}");
		assert_eq!(bench.ledger.take_stop().unwrap(), Some(stop));
		assert_eq!(bench.ledger.take_stop().unwrap(), None);
	}
}

#[test]
fn the_user_turning_fast_mode_off_leaves_no_stop_notice() {
	let bench = PairingBench::new();
	bench.pair_instance("relay-a");
	bench.ledger.forget(None).unwrap();
	assert_eq!(bench.ledger.take_stop().unwrap(), None);
}

#[test]
fn barring_unenrolls_drops_the_queued_ones_and_takes_no_more_until_the_next_pairing(
) {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	ledger.queue_unenroll(&record()).unwrap();
	ledger.bar_unenrolls().unwrap();
	assert_eq!(ledger.orphaned_records(), Default::default());
	assert!(!ledger.orphans_pending());

	ledger.queue_unenroll(&record()).unwrap();
	ledger.forget(None).unwrap();
	ledger.drop_orphans(None).unwrap();
	ledger.queue_unenroll(&record()).unwrap();
	assert_eq!(ledger.orphaned_records(), Default::default());

	bench.pair_instance("relay-a");
	assert_eq!(ledger.orphaned_records(), Default::default());
	ledger.forget(None).unwrap();
	assert_eq!(ledger.orphaned_records(), [record()].into());
}

#[test]
fn an_unfinished_stop_outlives_the_pairing_it_stops_and_ends_with_the_next_one()
{
	let bench = PairingBench::new();
	for stop in [Stop::Unverified, Stop::Outdated] {
		bench.pair_instance("relay-a");
		bench.ledger.begin_stop(stop).unwrap();
		bench.ledger.forget(Some(stop)).unwrap();
		bench.ledger.drop_orphans(None).unwrap();
		assert_eq!(bench.ledger.unfinished_stop(), Some(stop));
		bench.ledger.end_stop().unwrap();
		assert_eq!(bench.ledger.unfinished_stop(), None);

		bench.ledger.begin_stop(stop).unwrap();
		bench.pair_instance("relay-a");
		assert_eq!(bench.ledger.unfinished_stop(), None);
	}
}

#[test]
fn forgetting_keeps_the_enrolled_credential_until_the_server_unenrolls_it() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_instance("relay-a");
	ledger.forget(None).unwrap();
	assert_eq!(ledger.orphaned_records(), [record()].into());
	ledger.drop_orphans(None).unwrap();
	assert_eq!(ledger.orphaned_records(), [record()].into());
	assert!(ledger.orphans_pending());
	ledger.record_unenrolled(&record()).unwrap();
	assert!(!ledger.orphans_pending());
	assert!(bench.values().is_empty());
}

#[test]
fn a_record_queued_twice_is_unenrolled_once() {
	let bench = PairingBench::new();
	bench.ledger.queue_unenroll(&record()).unwrap();
	let writes = bench.writes();
	bench.ledger.queue_unenroll(&record()).unwrap();
	assert_eq!(bench.writes(), writes);
	bench.ledger.queue_unenroll(&other_record()).unwrap();
	assert_eq!(
		bench.ledger.orphaned_records(),
		[record(), other_record()].into()
	);
}

#[test]
fn a_queued_record_keeps_its_credential_kind_and_never_shows_it() {
	let delegated = RelayRecord {
		p256dh: P256DH.to_owned(),
		credential: Credential::AppKey(APP_KEY_SECRET.to_owned()),
	};
	let bench = PairingBench::new();
	bench.ledger.queue_unenroll(&delegated).unwrap();
	assert_eq!(bench.ledger.orphaned_records(), [delegated.clone()].into());
	let Some(Stored::Strings(entries)) =
		bench.values().get("orphaned_records").cloned()
	else {
		panic!("queued as a set");
	};
	let shown = format!("{:?}", Edit::put_strings("orphaned_records", entries));
	assert!(!shown.contains(APP_KEY_SECRET), "{shown}");
	assert!(!format!("{delegated:?}").contains(APP_KEY_SECRET));
}

#[test]
fn a_pairing_can_commit_before_the_server_has_a_token() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:t0");
	ledger.record_registered("id:t0").unwrap();
	bench.pair_waiting(Pairing::default());
	assert!(ledger.paired());
	assert_eq!(ledger.fcm_token(), None);
	assert_eq!(ledger.pending_delete(), set(&["id:t0"]));
	assert!(!ledger.registration_due());
	assert!(ledger.accept_resync("relay-a", NOW + 1, "id:t1").unwrap());
	assert_eq!(ledger.fcm_token().as_deref(), Some("id:t1"));
	assert!(ledger.registration_due());
}

#[test]
fn a_write_the_store_refuses_is_reported_and_changes_nothing() {
	let bench = PairingBench::new();
	bench.pair_instance("relay-a");
	bench.store().refuse("seen");
	let writes = bench.writes();
	assert_eq!(bench.ledger.seen_before("aa"), Err(super::Unwritten));
	assert_eq!(bench.writes(), writes);
	assert!(bench.ledger.paired());
}

#[test]
fn forgetting_a_pairing_whose_credential_cannot_be_sealed_still_forgets_it_and_counts_the_record(
) {
	let dropped = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
	let counted = std::sync::Arc::clone(&dropped);
	let bench = PairingBench::new();
	let ledger = crate::ledger::Ledger::new(
		crate::test_support::MemoryStore::default(),
		|| NOW,
	)
	.on_records_dropped(move |count| counted.lock().unwrap().push(count));
	ledger
		.commit(&RelayCommitment {
			instance: "relay-a".to_owned(),
			relay_key_hex: REFERENCE_PUBLIC.to_owned(),
			profile_id: PROFILE.to_owned(),
			fcm_token: Some("id:t1".to_owned()),
			to: Some(DEVICE_TOKEN.to_owned()),
			p256dh: P256DH.to_owned(),
			credential: Credential::Auth(AUTH_SECRET.to_owned()),
			resync_ts: NOW,
		})
		.unwrap();
	ledger.store().refuse("orphaned_records");
	assert_eq!(ledger.forget(None), Ok(true));
	assert!(!ledger.paired());
	assert_eq!(ledger.enrollment(), None);
	assert_eq!(ledger.orphaned_records(), Default::default());
	assert_eq!(
		ledger.orphans().map(|orphans| orphans.tokens),
		Some(set(&["id:t1"]))
	);
	assert_eq!(*dropped.lock().unwrap(), [1]);
	drop(bench);
}

#[test]
fn forgetting_during_an_unfinished_stop_queues_no_unenroll_and_keeps_its_reason(
) {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let bench = PairingBench::new();
		bench.pair_instance("relay-a");
		bench.ledger.begin_stop(stop).unwrap();
		bench.ledger.forget(None).unwrap();
		assert_eq!(
			bench.ledger.orphaned_records(),
			Default::default(),
			"{stop:?}"
		);
		assert_eq!(bench.ledger.take_stop().unwrap(), Some(stop), "{stop:?}");
	}
}

#[test]
fn forgetting_while_unenrolls_are_barred_queues_nothing() {
	let bench = PairingBench::new();
	bench.pair_instance("relay-a");
	bench.ledger.bar_unenrolls().unwrap();
	bench.ledger.forget(None).unwrap();
	assert_eq!(bench.ledger.orphaned_records(), Default::default());
	assert!(!bench.ledger.paired());
}

#[test]
fn the_ledger_keeps_its_bookkeeping_under_the_names_existing_installs_read() {
	let mut names = BTreeSet::new();
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	ledger.set_setup_instance(Some("relay-a")).unwrap();
	names.extend(bench.values().into_keys());
	bench.pair_token("relay-a", "id:t0");
	ledger.record_registered("id:t0").unwrap();
	ledger.record_deleted("id:t0").unwrap();
	ledger.seen_before("aa").unwrap();
	ledger.record_checked().unwrap();
	ledger.put_off_check(60).unwrap();
	ledger.registration_cancelled("id:t0").unwrap();
	ledger.replace_stop_retry(NOW).unwrap();
	ledger.retire().unwrap();
	ledger
		.mark_broken(RelayBreak::RecordGone, "relay-a", None)
		.unwrap();
	ledger.bar_unenrolls().unwrap();
	ledger.begin_stop(Stop::Unverified).unwrap();
	names.extend(bench.values().into_keys());
	ledger.forget(None).unwrap();
	names.extend(bench.values().into_keys());

	let queued = PairingBench::new();
	queued.pair_token("relay-a", "id:t1");
	queued.ledger.forget(None).unwrap();
	names.extend(queued.values().into_keys());

	assert_eq!(
		names,
		set(&[
			"auth",
			"broken",
			"check_put_off_until",
			"deleted_token",
			"fcm_token",
			"instance",
			"landing_tokens",
			"last_check",
			"last_resync_ts",
			"orphaned_profile",
			"orphaned_records",
			"orphaned_tokens",
			"p256dh",
			"pending_delete",
			"profile_id",
			"registered",
			"relay_key",
			"retiring",
			"seen",
			"setup_instance",
			"stop",
			"stop_retry_due",
			"to",
			"unenrolls_barred",
			"unfinished_stop",
		])
	);
}

#[test]
fn an_expired_landing_mark_is_dropped_by_the_next_write() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	ledger.registration_cancelled("id:t0").unwrap();
	bench.advance(super::LANDING_SECONDS);
	assert!(!ledger.landing("id:t0"));
	ledger.registration_cancelled("id:t1").unwrap();
	assert!(ledger.landing("id:t1"));
	assert_eq!(
		super::Store::strings(ledger.store(), "landing_tokens").len(),
		1
	);
	bench.advance(super::LANDING_SECONDS);
	ledger.registration_answered("id:t2").unwrap();
	assert!(super::Store::strings(ledger.store(), "landing_tokens").is_empty());
}

#[test]
fn a_forget_that_fails_for_any_reason_but_sealing_keeps_the_record_for_unenrolling(
) {
	let bench = PairingBench::new();
	bench.pair_instance("relay-a");
	bench.ledger.store().refuse_once("instance");
	assert_eq!(bench.ledger.forget(None), Err(super::Unwritten));
	assert!(bench.ledger.paired());
	assert!(bench.ledger.orphaned_records().is_empty());

	assert!(bench.ledger.forget(None).is_ok());
	assert!(!bench.ledger.paired());
	assert_eq!(bench.ledger.orphaned_records().len(), 1);
}

#[test]
fn a_pause_marks_only_a_pairing_and_ends_with_it() {
	let bench = PairingBench::new();
	bench.ledger.pause().unwrap();
	assert!(!bench.ledger.paused());
	assert!(bench.keys().is_empty());

	bench.pair_instance("relay-a");
	bench.ledger.pause().unwrap();
	assert!(bench.ledger.paused());
	bench.pair_instance("relay-b");
	assert!(!bench.ledger.paused());

	for stop in [None, Some(Stop::Unverified), Some(Stop::Outdated)] {
		bench.pair_instance("relay-a");
		bench.ledger.pause().unwrap();
		bench.ledger.forget(stop).unwrap();
		assert!(!bench.ledger.paused(), "{stop:?}");
		bench.ledger.take_stop().unwrap();
		bench.ledger.drop_orphans(None).unwrap();
	}
}

#[test]
fn a_paused_pairing_owes_grindr_only_the_deletes_of_its_tokens() {
	let bench = PairingBench::new();
	bench.pair_token("relay-a", "id:t0");
	bench.ledger.record_registered("id:t0").unwrap();
	assert!(!bench.ledger.registration_due());

	bench.ledger.pause().unwrap();
	assert!(bench.ledger.registration_due());
	bench.ledger.retire().unwrap();
	assert!(!bench.ledger.registration_due());
	bench.ledger.unretire().unwrap();
	assert!(bench.ledger.registration_due());

	bench.ledger.record_deleted("id:t0").unwrap();
	assert!(!bench.ledger.registration_due());
	assert_eq!(bench.ledger.fcm_token().as_deref(), Some("id:t0"));

	bench.ledger.resume().unwrap();
	assert!(bench.ledger.registration_due());
}

#[test]
fn a_commit_writes_the_edits_it_is_handed_in_the_same_write() {
	let bench = PairingBench::new();
	let writes = bench.writes();

	bench
		.ledger
		.commit_with(Committing {
			commitment: &delegated_commitment(),
			also: vec![
				Edit::PutString {
					key: "ua_key".to_owned(),
					value: "promoted".to_owned(),
				},
				Edit::Remove {
					key: "setup_ua_key".to_owned(),
				},
			],
		})
		.unwrap();

	assert_eq!(bench.writes(), writes + 1);
	assert_eq!(bench.values().get("ua_key"), Some(&text("promoted")));
	assert!(!bench.keys().contains("setup_ua_key"));
	assert!(bench.ledger.paired());
	assert_eq!(bench.ledger.fcm_token().as_deref(), Some("id:t1"));
}

#[test]
fn a_commit_the_store_refuses_writes_none_of_the_edits_it_was_handed() {
	let bench = PairingBench::new();
	bench.store().refuse("ua_key");

	let committed = bench.ledger.commit_with(Committing {
		commitment: &delegated_commitment(),
		also: vec![Edit::PutString {
			key: "ua_key".to_owned(),
			value: "promoted".to_owned(),
		}],
	});

	assert!(committed.is_err());
	assert!(!bench.keys().contains("ua_key"));
	assert!(!bench.ledger.paired());
}

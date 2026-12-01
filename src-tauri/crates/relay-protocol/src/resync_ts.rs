pub const RESYNC_SKEW_SECONDS: i64 = 3600;

pub fn clamped_resync_ts(ts: i64, now_seconds: i64) -> i64 {
	ts.min(now_seconds.saturating_add(RESYNC_SKEW_SECONDS))
}

#[cfg(test)]
mod tests {
	use super::clamped_resync_ts;

	const NOW: i64 = 1793000000;

	fn accepted(ts: i64, last_ts: i64, now_seconds: i64) -> bool {
		ts > clamped_resync_ts(last_ts, now_seconds)
	}

	#[test]
	fn a_ts_past_the_skew_window_is_clamped_to_one_hour_past_the_phone_clock() {
		assert_eq!(clamped_resync_ts(NOW + 86400, NOW), NOW + 3600);
		assert_eq!(clamped_resync_ts(NOW + 3601, NOW), NOW + 3600);
	}

	#[test]
	fn a_current_past_or_in_window_ts_is_unchanged() {
		for ts in [NOW, NOW - 86400, NOW + 60, NOW + 3600] {
			assert_eq!(clamped_resync_ts(ts, NOW), ts);
		}
	}

	#[test]
	fn a_relay_ahead_of_the_phone_by_a_constant_offset_still_advances_on_every_resync(
	) {
		let offset = 2 * 86400;
		let mut last_ts = clamped_resync_ts(NOW + offset, NOW);
		for phone_time in [NOW + 1, NOW + 60, NOW + 3600, NOW + 86400] {
			let ts = phone_time + offset;
			assert!(accepted(ts, last_ts, phone_time));
			let stored = clamped_resync_ts(ts, phone_time);
			assert!(stored > last_ts);
			last_ts = stored;
		}
	}

	#[test]
	fn a_future_dated_resync_holds_back_current_ones_no_longer_than_the_skew_window(
	) {
		let last_ts = clamped_resync_ts(NOW + 30 * 86400, NOW);
		assert!(!accepted(NOW + 60, last_ts, NOW + 60));
		assert!(accepted(NOW + 3601, last_ts, NOW + 3601));
	}

	#[test]
	fn a_replayed_or_older_resync_is_still_refused_while_both_clocks_agree() {
		let last_ts = clamped_resync_ts(NOW, NOW);
		assert!(!accepted(NOW, last_ts, NOW + 10));
		assert!(!accepted(NOW - 1, last_ts, NOW + 10));
		assert!(accepted(NOW + 10, last_ts, NOW + 10));
	}
}

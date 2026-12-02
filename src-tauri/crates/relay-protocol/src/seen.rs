pub const SEEN_CAPACITY: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
	pub repeated: bool,
	pub ring: Vec<String>,
}

pub fn seen_remember(ring: &[String], signature_hex: &str) -> Seen {
	remember_within(ring, signature_hex, SEEN_CAPACITY)
}

fn remember_within(
	ring: &[String],
	signature_hex: &str,
	capacity: usize,
) -> Seen {
	if ring.iter().any(|seen| seen == signature_hex) {
		return Seen {
			repeated: true,
			ring: newest(ring, capacity).to_vec(),
		};
	}
	let mut grown = ring.to_vec();
	grown.push(signature_hex.to_owned());
	Seen {
		repeated: false,
		ring: newest(&grown, capacity).to_vec(),
	}
}

fn newest(ring: &[String], capacity: usize) -> &[String] {
	&ring[ring.len().saturating_sub(capacity)..]
}

#[cfg(test)]
mod tests {
	use super::{remember_within, seen_remember};

	fn ring(entries: &[&str]) -> Vec<String> {
		entries.iter().map(|entry| (*entry).to_owned()).collect()
	}

	#[test]
	fn a_new_signature_is_not_repeated_and_is_added_as_the_newest_entry() {
		let seen = seen_remember(&ring(&["a", "b"]), "c");
		assert!(!seen.repeated);
		assert_eq!(seen.ring, ring(&["a", "b", "c"]));
	}

	#[test]
	fn a_signature_already_in_the_ring_is_repeated_and_leaves_the_ring_as_it_was(
	) {
		let seen = seen_remember(&ring(&["a", "b", "c"]), "a");
		assert!(seen.repeated);
		assert_eq!(seen.ring, ring(&["a", "b", "c"]));
	}

	#[test]
	fn the_ring_keeps_only_the_newest_64_signatures() {
		let mut kept = Vec::new();
		for index in 0..70 {
			kept = seen_remember(&kept, &format!("sig-{index}")).ring;
		}
		assert_eq!(kept.len(), 64);
		assert_eq!(kept.first().map(String::as_str), Some("sig-6"));
		assert_eq!(kept.last().map(String::as_str), Some("sig-69"));
		assert!(!seen_remember(&kept, "sig-5").repeated);
		assert!(seen_remember(&kept, "sig-6").repeated);
	}

	#[test]
	fn a_smaller_capacity_drops_the_oldest_entries() {
		let seen = remember_within(&ring(&["a", "b", "c"]), "d", 2);
		assert_eq!(seen.ring, ring(&["c", "d"]));
	}

	#[test]
	fn a_stored_ring_larger_than_the_capacity_is_trimmed_to_its_newest_entries()
	{
		let stored: Vec<String> =
			(0..100).map(|index| format!("sig-{index}")).collect();
		assert_eq!(seen_remember(&stored, "sig-99").ring, stored[36..]);
		let mut expected = stored[37..].to_vec();
		expected.push("new".to_owned());
		assert_eq!(seen_remember(&stored, "new").ring, expected);
	}
}

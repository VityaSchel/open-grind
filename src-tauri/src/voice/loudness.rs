use std::sync::atomic::{AtomicU32, Ordering};

const UNHEARD: u32 = u32::MAX;

pub(super) struct Loudness(AtomicU32);

impl Loudness {
	pub(super) fn new() -> Self {
		Self(AtomicU32::new(UNHEARD))
	}

	pub(super) fn hear(&self, pcm: &[i16]) {
		if pcm.is_empty() {
			return;
		}
		let rms = u32::from(rms(pcm));
		let louder = |heard: u32| {
			Some(if heard == UNHEARD {
				rms
			} else {
				heard.max(rms)
			})
		};
		let _ = self
			.0
			.fetch_update(Ordering::SeqCst, Ordering::SeqCst, louder);
	}

	pub(super) fn take(&self) -> Option<u16> {
		u16::try_from(self.0.swap(UNHEARD, Ordering::SeqCst)).ok()
	}
}

fn rms(pcm: &[i16]) -> u16 {
	let squares: u64 = pcm
		.iter()
		.map(|sample| u64::from(sample.unsigned_abs()).pow(2))
		.sum();
	(squares / pcm.len() as u64).isqrt() as u16
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_loudness_is_the_root_mean_square() {
		for (pcm, loudness) in [
			(vec![0; 320], 0),
			(vec![1000; 320], 1000),
			(vec![-1000; 320], 1000),
			(vec![3000, -3000, 3000, -3000], 3000),
			(vec![300, 400], 353),
			(vec![i16::MIN; 2048], 32768),
			(vec![i16::MAX; 2048], 32767),
		] {
			assert_eq!(rms(&pcm), loudness, "{:?}", &pcm[..2]);
		}
	}

	#[test]
	fn nothing_was_heard_before_the_first_buffer() {
		assert_eq!(Loudness::new().take(), None);
	}

	#[test]
	fn the_loudest_buffer_since_the_last_look_is_told_once() {
		let loudness = Loudness::new();
		loudness.hear(&[100; 160]);
		loudness.hear(&[900; 160]);
		loudness.hear(&[300; 160]);

		assert_eq!(loudness.take(), Some(900));
		assert_eq!(loudness.take(), None);
	}

	#[test]
	fn silence_is_heard_as_silence() {
		let loudness = Loudness::new();
		loudness.hear(&[0; 160]);

		assert_eq!(loudness.take(), Some(0));
	}

	#[test]
	fn an_empty_buffer_is_not_heard() {
		let loudness = Loudness::new();
		loudness.hear(&[]);

		assert_eq!(loudness.take(), None);
	}

	#[test]
	fn the_loudest_possible_buffer_is_told() {
		let loudness = Loudness::new();
		loudness.hear(&[i16::MIN; 160]);

		assert_eq!(loudness.take(), Some(32768));
	}
}

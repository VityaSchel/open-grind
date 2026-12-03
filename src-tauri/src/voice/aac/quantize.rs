use std::ops::Range;

use zeroize::Zeroize;

use super::filterbank::LONG;
use super::huffman::MAX_MAGNITUDE;
use super::layout::Layout;

pub(super) const UNITY_SCALEFACTOR: i32 = 100;

const MAX_SCALEFACTOR: i32 = 255;
const ROUNDING: f32 = 0.36;

pub(super) struct Steps {
	pow43: Vec<f32>,
	narrowing: Vec<f32>,
	widening: Vec<f32>,
}

impl Steps {
	pub(super) fn new() -> Self {
		let scaled = |exponent: f64| -> Vec<f32> {
			(0..=MAX_SCALEFACTOR)
				.map(|sf| f64::from(sf - UNITY_SCALEFACTOR) * exponent)
				.map(|exponent| exponent.exp2() as f32)
				.collect()
		};
		Self {
			pow43: (0..=MAX_MAGNITUDE)
				.map(|q| f64::from(q).powf(4.0 / 3.0) as f32)
				.collect(),
			narrowing: scaled(-3.0 / 16.0),
			widening: scaled(1.0 / 4.0),
		}
	}
}

#[derive(PartialEq, Zeroize)]
pub(super) struct Prepared {
	magnitude: [f32; LONG],
	companded: [f32; LONG],
	negative: [bool; LONG],
}

impl Prepared {
	pub(super) const EMPTY: Self = Self {
		magnitude: [0.0; LONG],
		companded: [0.0; LONG],
		negative: [false; LONG],
	};

	pub(super) fn load(&mut self, spectrum: &[f32; LONG], layout: &Layout) {
		for group in 0..layout.groups() {
			let first = layout.windows_before(group);
			for band in 0..layout.bands() {
				let mut target = layout.group_band(group, band);
				for window in first..first + layout.group_len(group) {
					let base = window * layout.window_lines();
					for line in layout.window_band(band) {
						if let Some(index) = target.next() {
							self.place(index, spectrum[base + line]);
						}
					}
				}
			}
		}
	}

	fn place(&mut self, index: usize, value: f32) {
		let magnitude = value.abs();
		let root = magnitude.sqrt();
		self.magnitude[index] = magnitude;
		self.companded[index] = root * root.sqrt();
		self.negative[index] = value < 0.0;
	}

	pub(super) fn fill(
		&self,
		lines: Range<usize>,
		sf: i32,
		steps: &Steps,
		values: &mut [i32],
	) -> f32 {
		let narrowing = steps.narrowing[sf as usize];
		let widening = steps.widening[sf as usize];
		let mut noise = 0.0;
		for (index, value) in lines.zip(values) {
			let scaled = self.companded[index] * narrowing + ROUNDING;
			let q = (scaled as u32).min(MAX_MAGNITUDE);
			let restored = steps.pow43[q as usize] * widening;
			noise += (self.magnitude[index] - restored).powi(2);
			*value = if self.negative[index] {
				-(q as i32)
			} else {
				q as i32
			};
		}
		noise
	}

	pub(super) fn scalefactor_range(
		&self,
		lines: Range<usize>,
	) -> Option<(i32, i32)> {
		let peak = self.companded[lines].iter().copied().fold(0.0, f32::max);
		let reaching =
			|q: f32| UNITY_SCALEFACTOR as f32 + 16.0 / 3.0 * (peak / q).log2();
		let coarsest = reaching(1.0 - ROUNDING).floor();
		if peak <= 0.0 || coarsest < 0.0 {
			return None;
		}
		let finest = reaching(MAX_MAGNITUDE as f32).ceil();
		Some((
			(finest as i32).clamp(0, MAX_SCALEFACTOR),
			(coarsest as i32).clamp(0, MAX_SCALEFACTOR),
		))
	}
}

#[cfg(test)]
mod tests {
	use super::super::filterbank::WindowSequence;
	use super::super::huffman::largest_magnitude;
	use super::super::layout::grouped;
	use super::*;

	fn prepared(at: impl Fn(usize) -> f32) -> Box<Prepared> {
		let mut spectrum = [0.0; LONG];
		for (line, value) in spectrum.iter_mut().enumerate() {
			*value = at(line);
		}
		let mut layout = Layout::EMPTY;
		layout.start(WindowSequence::OnlyLong);
		let mut prepared = Box::new(Prepared::EMPTY);
		prepared.load(&spectrum, &layout);
		prepared
	}

	#[test]
	fn quantized_lines_are_restored_within_a_step() {
		let steps = Steps::new();
		let original = |line: usize| (line as f32 - 480.0) * 12.4;
		let prepared = prepared(original);
		let mut values = [0; 960];
		let noise =
			prepared.fill(0..960, UNITY_SCALEFACTOR, &steps, &mut values);

		let mut expected = 0.0;
		for (line, value) in values.iter().enumerate() {
			let original = original(line);
			let restored = (value.unsigned_abs() as f32).powf(4.0 / 3.0)
				* value.signum() as f32;
			let step = original.abs().powf(0.25) * 4.0 / 3.0;
			assert!((restored - original).abs() <= step * 0.6 + 1.0);
			expected += (restored - original).powi(2);
		}
		assert!((noise / expected - 1.0).abs() < 0.01);
	}

	#[test]
	fn grouped_short_windows_are_interleaved_band_by_band() {
		let mut spectrum = [0.0; LONG];
		for (line, value) in spectrum.iter_mut().enumerate() {
			*value = line as f32;
		}
		let mut prepared = Prepared::EMPTY;
		prepared.load(&spectrum, &grouped(&[2, 6]));

		assert_eq!(
			prepared.magnitude[..9],
			[0.0, 1.0, 2.0, 3.0, 128.0, 129.0, 130.0, 131.0, 4.0]
		);
		assert_eq!(prepared.magnitude[256..258], [256.0, 257.0]);
		assert_eq!(prepared.magnitude[260..262], [384.0, 385.0]);
	}

	#[test]
	fn the_scalefactor_range_spans_one_step_to_the_largest_magnitude() {
		let steps = Steps::new();
		for loudest in [3.0, 4_000.0, 6.0e7] {
			let prepared = prepared(|line| loudest * line as f32 / 64.0);
			let mut values = [0; 65];
			let (finest, coarsest) =
				prepared.scalefactor_range(0..65).expect("a range");
			let mut largest = |sf| {
				prepared.fill(0..65, sf, &steps, &mut values);
				largest_magnitude(&values)
			};

			assert_eq!(largest(coarsest), 1);
			assert_eq!(largest(coarsest + 1), 0);
			assert!(largest(finest) <= MAX_MAGNITUDE);
			assert!(finest == 0 || largest(finest) > MAX_MAGNITUDE / 2);
		}
	}

	#[test]
	fn silence_has_no_scalefactors_to_choose_from() {
		assert_eq!(prepared(|_| 0.0).scalefactor_range(0..64), None);
	}
}

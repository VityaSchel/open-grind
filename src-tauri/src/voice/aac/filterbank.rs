use std::f64::consts::PI;

use zeroize::{DefaultIsZeroes, Zeroize};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum WindowSequence {
	#[default]
	OnlyLong = 0,
	LongStart = 1,
	EightShort = 2,
	LongStop = 3,
}

impl DefaultIsZeroes for WindowSequence {}

impl WindowSequence {
	fn ends_short(self) -> bool {
		matches!(self, Self::LongStart | Self::EightShort)
	}

	pub(super) fn choose(
		previous: Self,
		short: bool,
		next_short: bool,
	) -> Self {
		if short || (previous.ends_short() && next_short) {
			Self::EightShort
		} else if previous.ends_short() {
			Self::LongStop
		} else if next_short {
			Self::LongStart
		} else {
			Self::OnlyLong
		}
	}
}

pub(super) const LONG: usize = 1024;
pub(super) const SHORT: usize = 128;
pub(super) const SHORT_WINDOWS: usize = LONG / SHORT;
pub(super) const SHORT_OFFSET: usize = (LONG - SHORT) / 2;

type Complex = (f64, f64);

#[derive(PartialEq, Zeroize)]
pub(super) struct TransformScratch {
	windowed: [f32; 2 * LONG],
	folded: [f64; LONG],
	fft: [Complex; LONG / 2],
}

impl TransformScratch {
	pub(super) const EMPTY: Self = Self {
		windowed: [0.0; 2 * LONG],
		folded: [0.0; LONG],
		fft: [(0.0, 0.0); LONG / 2],
	};
}

fn unit(angle: f64) -> Complex {
	(angle.cos(), angle.sin())
}

fn rotate(value: Complex, by: Complex) -> Complex {
	(
		value.0 * by.0 - value.1 * by.1,
		value.0 * by.1 + value.1 * by.0,
	)
}

struct Mdct {
	before: Vec<Complex>,
	after: Vec<Complex>,
	fft: Fft,
}

impl Mdct {
	fn new(samples: usize) -> Self {
		let lines = samples / 2;
		let points = samples / 4;
		Self {
			before: (0..points)
				.map(|j| unit(-PI * (4 * j + 1) as f64 / (4 * lines) as f64))
				.collect(),
			after: (0..points)
				.map(|k| unit(-PI * k as f64 / lines as f64))
				.collect(),
			fft: Fft::new(points),
		}
	}

	fn forward(&self, scratch: &mut TransformScratch, output: &mut [f32]) {
		let lines = output.len();
		let half = lines / 2;
		let input = &scratch.windowed[..2 * lines];
		let folded = &mut scratch.folded[..lines];
		for j in 0..half {
			folded[j] = -f64::from(input[lines + half - 1 - j])
				- f64::from(input[lines + half + j]);
			folded[half + j] =
				f64::from(input[j]) - f64::from(input[lines - 1 - j]);
		}
		let points = &mut scratch.fft[..half];
		for (j, point) in points.iter_mut().enumerate() {
			*point = rotate(
				(folded[2 * j], folded[lines - 1 - 2 * j]),
				self.before[j],
			);
		}
		self.fft.forward(points);
		for (k, &point) in points.iter().enumerate() {
			let (re, im) = rotate(point, self.after[k]);
			output[2 * k] = (2.0 * re) as f32;
			output[lines - 1 - 2 * k] = (-2.0 * im) as f32;
		}
	}
}

struct Fft {
	twiddles: Vec<Complex>,
	bit_reverse: Vec<usize>,
}

impl Fft {
	fn new(size: usize) -> Self {
		let shift = usize::BITS - size.trailing_zeros();
		Self {
			bit_reverse: (0..size)
				.map(|index| index.reverse_bits() >> shift)
				.collect(),
			twiddles: (0..size / 2)
				.map(|k| unit(-2.0 * PI * k as f64 / size as f64))
				.collect(),
		}
	}

	fn forward(&self, data: &mut [Complex]) {
		let size = data.len();
		for (index, &target) in self.bit_reverse.iter().enumerate() {
			if target > index {
				data.swap(index, target);
			}
		}
		let mut length = 2;
		while length <= size {
			let half = length / 2;
			let stride = size / length;
			for butterfly in data.chunks_exact_mut(length) {
				let (even, odd) = butterfly.split_at_mut(half);
				for offset in 0..half {
					let rotated =
						rotate(odd[offset], self.twiddles[offset * stride]);
					let kept = even[offset];
					even[offset] = (kept.0 + rotated.0, kept.1 + rotated.1);
					odd[offset] = (kept.0 - rotated.0, kept.1 - rotated.1);
				}
			}
			length *= 2;
		}
	}
}

pub(super) struct FilterBank {
	long: Mdct,
	short: Mdct,
	long_window: Vec<f32>,
	short_window: Vec<f32>,
}

fn sine_window(length: usize) -> Vec<f32> {
	(0..length)
		.map(|n| (PI / length as f64 * (n as f64 + 0.5)).sin() as f32)
		.collect()
}

impl FilterBank {
	pub(super) fn new() -> Self {
		Self {
			long: Mdct::new(2 * LONG),
			short: Mdct::new(2 * SHORT),
			long_window: sine_window(2 * LONG),
			short_window: sine_window(2 * SHORT),
		}
	}

	pub(super) fn analyze(
		&self,
		block: &[f32],
		sequence: WindowSequence,
		scratch: &mut TransformScratch,
		output: &mut [f32; LONG],
	) {
		if sequence == WindowSequence::EightShort {
			for (window, lines) in output.chunks_exact_mut(SHORT).enumerate() {
				let start = SHORT_OFFSET + window * SHORT;
				for n in 0..2 * SHORT {
					scratch.windowed[n] =
						block[start + n] * self.short_window[n];
				}
				self.short.forward(scratch, lines);
			}
			return;
		}
		for (n, &sample) in block[..2 * LONG].iter().enumerate() {
			scratch.windowed[n] = sample * self.long_window_value(sequence, n);
		}
		self.long.forward(scratch, output);
	}

	fn long_window_value(&self, sequence: WindowSequence, n: usize) -> f32 {
		let short_end = SHORT_OFFSET + SHORT;
		match (sequence, n < LONG) {
			(WindowSequence::LongStop, true) => {
				if n < SHORT_OFFSET {
					0.0
				} else if n < short_end {
					self.short_window[n - SHORT_OFFSET]
				} else {
					1.0
				}
			}
			(WindowSequence::LongStart, false) => {
				let m = n - LONG;
				if m < SHORT_OFFSET {
					1.0
				} else if m < short_end {
					self.short_window[SHORT + m - SHORT_OFFSET]
				} else {
					0.0
				}
			}
			_ => self.long_window[n],
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn phase(samples: usize, sample: usize, line: usize) -> f64 {
		let shift = (samples as f64 / 2.0 + 1.0) / 2.0;
		2.0 * PI / samples as f64
			* (sample as f64 + shift)
			* (line as f64 + 0.5)
	}

	fn direct_mdct(input: &[f32]) -> Vec<f64> {
		(0..input.len() / 2)
			.map(|line| {
				2.0 * input
					.iter()
					.enumerate()
					.map(|(sample, &x)| {
						f64::from(x) * phase(input.len(), sample, line).cos()
					})
					.sum::<f64>()
			})
			.collect()
	}

	fn inverse_mdct(spectrum: &[f32]) -> Vec<f64> {
		let samples = spectrum.len() * 2;
		(0..samples)
			.map(|sample| {
				2.0 / samples as f64
					* spectrum
						.iter()
						.enumerate()
						.map(|(line, &x)| {
							f64::from(x) * phase(samples, sample, line).cos()
						})
						.sum::<f64>()
			})
			.collect()
	}

	#[test]
	fn the_fast_mdct_matches_the_definition() {
		for samples in [16, 256, 2048] {
			let mut scratch = TransformScratch::EMPTY;
			for (i, sample) in
				scratch.windowed[..samples].iter_mut().enumerate()
			{
				*sample = ((i * 7919) % 101) as f32 / 50.0 - 1.0;
			}
			let input = scratch.windowed[..samples].to_vec();
			let mut fast = vec![0.0; samples / 2];
			Mdct::new(samples).forward(&mut scratch, &mut fast);

			for (fast, direct) in fast.iter().zip(direct_mdct(&input)) {
				assert!(
					(f64::from(*fast) - direct).abs() < 1e-3,
					"{fast} vs {direct} at {samples} samples"
				);
			}
		}
	}

	#[test]
	fn short_runs_are_entered_and_left_through_start_and_stop_windows() {
		use WindowSequence::*;
		let choose = WindowSequence::choose;

		assert_eq!(choose(OnlyLong, false, false), OnlyLong);
		assert_eq!(choose(OnlyLong, false, true), LongStart);
		assert_eq!(choose(LongStart, true, false), EightShort);
		assert_eq!(choose(EightShort, false, false), LongStop);
		assert_eq!(choose(EightShort, false, true), EightShort);
		assert_eq!(choose(LongStop, false, true), LongStart);
	}

	#[test]
	fn start_short_and_stop_blocks_overlap_to_the_original_signal() {
		let bank = FilterBank::new();
		let sequences = [
			WindowSequence::OnlyLong,
			WindowSequence::LongStart,
			WindowSequence::EightShort,
			WindowSequence::LongStop,
			WindowSequence::OnlyLong,
		];
		let total = LONG * (sequences.len() + 1);
		let signal: Vec<f32> = (0..total)
			.map(|i| (i as f32 * 0.05).sin() * 1000.0 + ((i * 31) % 17) as f32)
			.collect();
		let mut output = vec![0.0_f64; total];
		for (index, &sequence) in sequences.iter().enumerate() {
			let block = &signal[index * LONG..(index + 2) * LONG];
			let mut scratch = TransformScratch::EMPTY;
			let mut spectrum = [0.0; LONG];
			bank.analyze(block, sequence, &mut scratch, &mut spectrum);
			let mut time = vec![0.0_f64; 2 * LONG];
			if sequence == WindowSequence::EightShort {
				for (window, lines) in spectrum.chunks_exact(SHORT).enumerate()
				{
					for (n, value) in inverse_mdct(lines).iter().enumerate() {
						time[SHORT_OFFSET + window * SHORT + n] +=
							value * f64::from(bank.short_window[n]);
					}
				}
			} else {
				for (n, value) in inverse_mdct(&spectrum).iter().enumerate() {
					time[n] =
						value * f64::from(bank.long_window_value(sequence, n));
				}
			}
			for (n, value) in time.iter().enumerate() {
				output[index * LONG + n] += value;
			}
		}

		for i in LONG..LONG * sequences.len() {
			assert!(
				(output[i] - f64::from(signal[i])).abs() < 0.05,
				"sample {i}: {} vs {}",
				output[i],
				signal[i]
			);
		}
	}
}

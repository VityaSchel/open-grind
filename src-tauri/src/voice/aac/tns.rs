use std::f32::consts::FRAC_PI_2;

use zeroize::Zeroize;

use super::bits::BitWriter;
use super::filterbank::LONG;
use super::layout::{Layout, LONG_BANDS};
use super::psy::Masking;

const ORDER: usize = 8;
const FIRST_BAND: usize = 17;
const SCALEFACTOR_BANDS: usize = LONG_BANDS + 1;
const USEFUL_GAIN: f32 = 1.2;
const COEFFICIENT_BITS: u32 = 4;
const POSITIVE_STEPS: f32 = 7.5 / FRAC_PI_2;
const NEGATIVE_STEPS: f32 = 8.5 / FRAC_PI_2;

#[derive(PartialEq, Zeroize)]
pub(super) struct NoiseShaping {
	order: usize,
	indexes: [i32; ORDER],
	whitened: [f32; LONG],
	correlation: [f32; ORDER + 1],
	predictor: [f32; ORDER + 1],
	previous: [f32; ORDER + 1],
	reflection: [f32; ORDER],
}

impl NoiseShaping {
	pub(super) const EMPTY: Self = Self {
		order: 0,
		indexes: [0; ORDER],
		whitened: [0.0; LONG],
		correlation: [0.0; ORDER + 1],
		predictor: [0.0; ORDER + 1],
		previous: [0.0; ORDER + 1],
		reflection: [0.0; ORDER],
	};

	pub(super) fn shape(
		&mut self,
		spectrum: &mut [f32; LONG],
		layout: &Layout,
		masking: &mut Masking,
	) {
		self.order = 0;
		if layout.is_short() {
			return;
		}
		self.whiten(spectrum, layout, masking);
		self.correlate(layout);
		if self.predict() < USEFUL_GAIN {
			return;
		}
		self.round_reflections();
		if self.order == 0 {
			return;
		}
		self.filter(spectrum, layout);
		for band in FIRST_BAND..LONG_BANDS {
			let energy: f32 = spectrum[layout.window_band(band)]
				.iter()
				.map(|x| x * x)
				.sum();
			if masking.energies[band] > 0.0 {
				let change = energy / masking.energies[band];
				masking.thresholds[band] =
					(masking.thresholds[band] * change).max(f32::MIN_POSITIVE);
			}
			masking.energies[band] = energy;
		}
	}

	pub(super) fn write(&self, writer: &mut BitWriter) {
		writer.write_bool(self.order > 0);
		if self.order == 0 {
			return;
		}
		writer.write(1, 2);
		writer.write(1, 1);
		writer.write((SCALEFACTOR_BANDS - FIRST_BAND) as u32, 6);
		writer.write(self.order as u32, 5);
		writer.write_bool(false);
		writer.write_bool(false);
		for &index in &self.indexes[..self.order] {
			writer.write(index as u32, COEFFICIENT_BITS);
		}
	}

	fn whiten(
		&mut self,
		spectrum: &[f32; LONG],
		layout: &Layout,
		masking: &Masking,
	) {
		for band in FIRST_BAND..LONG_BANDS {
			let lines = layout.window_band(band);
			let level =
				(masking.energies[band] / lines.len() as f32 + 1.0).sqrt();
			for line in lines {
				self.whitened[line] = spectrum[line] / level;
			}
		}
	}

	fn correlate(&mut self, layout: &Layout) {
		let first = layout.window_band(FIRST_BAND).start;
		let lines = &self.whitened[first..layout.cutoff()];
		for (lag, sum) in self.correlation.iter_mut().enumerate() {
			*sum = lines.iter().zip(&lines[lag..]).map(|(a, b)| a * b).sum();
		}
	}

	fn predict(&mut self) -> f32 {
		let total = self.correlation[0];
		let mut error = total;
		self.predictor = [0.0; ORDER + 1];
		self.predictor[0] = 1.0;
		self.reflection = [0.0; ORDER];
		for m in 1..=ORDER {
			if error <= total * 1e-6 {
				break;
			}
			let correlated: f32 = (0..m)
				.map(|i| self.predictor[i] * self.correlation[m - i])
				.sum();
			let reflection = -correlated / error;
			self.step_up(m, reflection);
			self.reflection[m - 1] = reflection;
			error *= 1.0 - reflection * reflection;
		}
		if error > 0.0 {
			total / error
		} else {
			0.0
		}
	}

	fn step_up(&mut self, m: usize, reflection: f32) {
		self.previous = self.predictor;
		for i in 1..m {
			self.predictor[i] += reflection * self.previous[m - i];
		}
		self.predictor[m] = reflection;
	}

	fn round_reflections(&mut self) {
		self.order = 0;
		for m in 0..ORDER {
			let angle = self.reflection[m].clamp(-1.0, 1.0).asin();
			let steps = if angle >= 0.0 {
				POSITIVE_STEPS
			} else {
				NEGATIVE_STEPS
			};
			self.indexes[m] = ((angle * steps).round() as i32).clamp(-8, 7);
			if self.indexes[m] != 0 {
				self.order = m + 1;
			}
		}
		self.predictor = [0.0; ORDER + 1];
		self.predictor[0] = 1.0;
		for m in 0..self.order {
			self.step_up(m + 1, restored_reflection(self.indexes[m]));
		}
	}

	fn filter(&self, spectrum: &mut [f32; LONG], layout: &Layout) {
		let first = layout.window_band(FIRST_BAND).start;
		for line in (first..layout.cutoff()).rev() {
			let reach = self.order.min(line - first);
			for lag in 1..=reach {
				spectrum[line] += self.predictor[lag] * spectrum[line - lag];
			}
		}
	}
}

fn restored_reflection(index: i32) -> f32 {
	let steps = if index >= 0 {
		POSITIVE_STEPS
	} else {
		NEGATIVE_STEPS
	};
	(index as f32 / steps).sin()
}

#[cfg(test)]
mod tests {
	use super::super::filterbank::{
		FilterBank, TransformScratch, WindowSequence,
	};
	use super::super::layout::grouped;
	use super::super::psy::BandModel;
	use super::*;

	struct Analysis {
		spectrum: [f32; LONG],
		layout: Layout,
		masking: Masking,
	}

	fn analyze(at: impl Fn(usize) -> f32) -> Box<Analysis> {
		let bank = FilterBank::new();
		let block: Vec<f32> = (0..2 * LONG).map(at).collect();
		let mut analysis = Box::new(Analysis {
			spectrum: [0.0; LONG],
			layout: Layout::EMPTY,
			masking: Masking::EMPTY,
		});
		analysis.layout.start(WindowSequence::OnlyLong);
		let mut scratch = Box::new(TransformScratch::EMPTY);
		bank.analyze(
			&block,
			WindowSequence::OnlyLong,
			&mut scratch,
			&mut analysis.spectrum,
		);
		let model = BandModel::new(&bank, WindowSequence::OnlyLong);
		analysis.masking.analyze(
			&analysis.spectrum,
			&model,
			&mut analysis.layout,
		);
		analysis
	}

	fn hiss(n: usize) -> f32 {
		let mixed = (n as u32 + 1).wrapping_mul(2_654_435_761);
		((mixed ^ (mixed >> 15)).wrapping_mul(2_246_822_519) >> 16) as f32
			- 32_768.0
	}

	fn decoder_filter(shaping: &NoiseShaping, spectrum: &mut [f32; LONG]) {
		let mut predictor = vec![1.0_f32];
		for &index in &shaping.indexes[..shaping.order] {
			let steps = if index >= 0 { 7.5 } else { 8.5 };
			let reflection =
				(index as f32 * std::f32::consts::FRAC_PI_2 / steps).sin();
			let before = predictor.clone();
			for lag in 1..before.len() {
				predictor[lag] += reflection * before[before.len() - lag];
			}
			predictor.push(reflection);
		}
		for line in 160..960 {
			for lag in 1..predictor.len().min(line - 160 + 1) {
				spectrum[line] -= predictor[lag] * spectrum[line - lag];
			}
		}
	}

	#[test]
	fn the_decoder_filter_undoes_the_shaping_of_a_burst() {
		let mut analysis = analyze(|n| match n {
			1_200..=1_260 => hiss(n) / 4.0,
			_ => hiss(n) / 2_000.0,
		});
		let original = analysis.spectrum;
		let mut shaping = NoiseShaping::EMPTY;
		let Analysis {
			spectrum,
			layout,
			masking,
		} = &mut *analysis;
		let energies = masking.energies;
		let thresholds = masking.thresholds;
		shaping.shape(spectrum, layout, masking);

		assert!(shaping.order > 0);
		let energy = |lines: &[f32]| lines.iter().map(|x| x * x).sum::<f32>();
		assert!(
			energy(&spectrum[160..960]) < energy(&original[160..960]) / 2.0
		);
		assert_eq!(spectrum[..160], original[..160]);
		assert_eq!(energies[..17], masking.energies[..17]);
		assert!(masking.thresholds[30] < thresholds[30]);

		decoder_filter(&shaping, spectrum);
		for (restored, original) in spectrum.iter().zip(&original) {
			assert!((restored - original).abs() < 1.0 + original.abs() * 1e-2);
		}
	}

	#[test]
	fn steady_noise_is_left_alone() {
		let mut analysis = analyze(|n| hiss(n) / 8.0);
		let original = analysis.spectrum;
		let mut shaping = NoiseShaping::EMPTY;
		let Analysis {
			spectrum,
			layout,
			masking,
		} = &mut *analysis;
		shaping.shape(spectrum, layout, masking);

		assert_eq!(*spectrum, original);
		let mut writer = BitWriter::EMPTY;
		shaping.write(&mut writer);
		assert_eq!(writer.bit_len(), 1);
	}

	#[test]
	fn short_windows_are_never_shaped() {
		let mut shaping = NoiseShaping::EMPTY;
		shaping.order = 4;
		let mut spectrum = [1.0; LONG];
		let mut masking = Masking::EMPTY;
		shaping.shape(&mut spectrum, &grouped(&[8]), &mut masking);

		assert_eq!(shaping.order, 0);
		assert_eq!(spectrum, [1.0; LONG]);
	}
}

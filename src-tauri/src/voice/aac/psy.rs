use std::ops::Range;

use zeroize::Zeroize;

use super::filterbank::{
	FilterBank, TransformScratch, WindowSequence, LONG, SHORT_WINDOWS,
};
use super::layout::{Layout, LONG_BANDS, MAX_BANDS};

const NYQUIST_HZ: f32 = 8_000.0;
const LOWER_SLOPE_DB: f32 = 27.0;
const UPPER_SLOPE_DB: f32 = 24.0;
const NOISE_OFFSET_DB: f32 = 4.0;
const TONAL_EXTRA_DB: f32 = 12.0;
const NOISE_FLATNESS_DB: f32 = 5.0;
const TONAL_FLATNESS_RANGE_DB: f32 = 10.0;
const SHAPING_EXPONENT: f32 = 0.55;
const SHAPING_REFERENCE: f32 = 1.0e7;
const FULL_SCALE: f64 = 32_768.0;
const FULL_SCALE_SPL: f32 = 96.0;
const TONALITY_SPAN: usize = 16;
const GROUP_RISE: f32 = 3.0;
const GROUP_FALL: f32 = 6.0;
const SUB_BLOCK: usize = 128;
const ATTACK_RATIO: f32 = 5.0;
const ATTACK_FLOOR: f32 = 4_000.0;

fn bark(frequency: f32) -> f32 {
	13.0 * (0.000_76 * frequency).atan()
		+ 3.5 * (frequency / 7500.0).powi(2).atan()
}

fn absolute_threshold_db(frequency: f32) -> f32 {
	let khz = (frequency / 1000.0).clamp(0.02, 20.0);
	3.64 * khz.powf(-0.8) - 6.5 * (-0.6 * (khz - 3.3).powi(2)).exp()
		+ 0.001 * khz.powi(4)
}

fn full_scale_energy(bank: &FilterBank, layout: &Layout) -> f32 {
	let lines = layout.window_lines();
	let cycles = ((lines / 4) as f64 + 0.5) / (2 * lines) as f64;
	let block: Vec<f32> = (0..2 * LONG)
		.map(|n| {
			let angle = 2.0 * std::f64::consts::PI * cycles * n as f64;
			(FULL_SCALE * angle.cos()) as f32
		})
		.collect();
	let mut spectrum = [0.0; LONG];
	let mut scratch = Box::new(TransformScratch::EMPTY);
	bank.analyze(&block, layout.sequence(), &mut scratch, &mut spectrum);
	spectrum[..lines].iter().map(|x| x * x).fold(0.0, f32::max)
}

fn spreading_toward(here: f32, maskers: &[f32]) -> [f32; LONG_BANDS] {
	let mut weights = [0.0; LONG_BANDS];
	for (weight, &masker) in weights.iter_mut().zip(maskers) {
		let distance = here - masker;
		let attenuation = if distance >= 0.0 {
			UPPER_SLOPE_DB * distance
		} else {
			-LOWER_SLOPE_DB * distance
		};
		*weight = 10_f32.powf(-attenuation / 10.0);
	}
	weights
}

pub(super) struct BandModel {
	spreading: Vec<[f32; LONG_BANDS]>,
	absolute: Vec<f32>,
}

impl BandModel {
	pub(super) fn new(bank: &FilterBank, sequence: WindowSequence) -> Self {
		let mut layout = Layout::EMPTY;
		layout.start(sequence);
		let full_scale = full_scale_energy(bank, &layout);
		let line_hz = NYQUIST_HZ / layout.window_lines() as f32;
		let centers: Vec<f32> = (0..layout.bands())
			.map(|band| {
				let lines = layout.window_band(band);
				bark((lines.start + lines.end) as f32 / 2.0 * line_hz)
			})
			.collect();
		let absolute_in = |lines: Range<usize>| {
			let width = lines.len() as f32;
			let quietest = lines
				.map(|line| {
					absolute_threshold_db((line as f32 + 0.5) * line_hz)
				})
				.fold(f32::INFINITY, f32::min);
			let level = (quietest - FULL_SCALE_SPL) / 10.0;
			full_scale * 10_f32.powf(level) * width
		};
		Self {
			spreading: centers
				.iter()
				.map(|&here| spreading_toward(here, &centers))
				.collect(),
			absolute: (0..layout.bands())
				.map(|band| absolute_in(layout.window_band(band)))
				.collect(),
		}
	}
}

#[derive(PartialEq, Zeroize)]
pub(super) struct Masking {
	pub(super) energies: [f32; MAX_BANDS],
	pub(super) thresholds: [f32; MAX_BANDS],
	maskers: [f32; LONG_BANDS],
}

impl Masking {
	pub(super) const EMPTY: Self = Self {
		energies: [0.0; MAX_BANDS],
		thresholds: [0.0; MAX_BANDS],
		maskers: [0.0; LONG_BANDS],
	};

	pub(super) fn analyze(
		&mut self,
		spectrum: &[f32; LONG],
		model: &BandModel,
		layout: &mut Layout,
	) {
		let windows = spectrum.chunks_exact(layout.window_lines());
		for (window, lines) in windows.enumerate() {
			self.analyze_window(window, lines, model, layout);
		}
		if layout.is_short() {
			self.group_similar_windows(layout);
		}
	}

	fn analyze_window(
		&mut self,
		window: usize,
		lines: &[f32],
		model: &BandModel,
		layout: &Layout,
	) {
		let bands = layout.bands();
		for band in 0..bands {
			let range = layout.window_band(band);
			let width = range.len() as f32;
			let offset =
				signal_to_mask_db(&lines[tonality_span(&range, lines.len())]);
			let energy: f32 = lines[range].iter().map(|x| x * x).sum();
			self.energies[window * bands + band] = energy;
			self.maskers[band] = energy / width * 10_f32.powf(-offset / 10.0);
		}
		let density_scale = (LONG / layout.window_lines()) as f32;
		for band in 0..bands {
			let spread: f32 = self.maskers[..bands]
				.iter()
				.zip(&model.spreading[band])
				.map(|(masker, weight)| masker * weight)
				.sum();
			let width = layout.window_band(band).len() as f32;
			self.thresholds[window * bands + band] = (width
				* flattened(spread, density_scale))
			.max(model.absolute[band]);
		}
	}

	fn group_similar_windows(&mut self, layout: &mut Layout) {
		let bands = layout.bands();
		let mut level = self.window_level(0, bands);
		for window in 1..SHORT_WINDOWS {
			let next = self.window_level(window, bands);
			let len = layout.group_len(layout.groups() - 1) as f32;
			if next > GROUP_RISE * level || next * GROUP_FALL < level {
				layout.begin_group();
				level = next;
			} else {
				layout.extend_group();
				level = (level * len + next) / (len + 1.0);
			}
		}
		for group in 0..layout.groups() {
			let first = layout.windows_before(group);
			let windows = first..first + layout.group_len(group);
			for band in 0..bands {
				let mut energy = 0.0;
				let mut threshold = 0.0;
				for window in windows.clone() {
					energy += self.energies[window * bands + band];
					threshold += self.thresholds[window * bands + band];
				}
				self.energies[group * bands + band] = energy;
				self.thresholds[group * bands + band] = threshold;
			}
		}
	}

	fn window_level(&self, window: usize, bands: usize) -> f32 {
		self.energies[window * bands + 1..(window + 1) * bands]
			.iter()
			.sum()
	}
}

fn flattened(density: f32, scale: f32) -> f32 {
	let reference = SHAPING_REFERENCE / scale;
	reference * (density / reference).powf(SHAPING_EXPONENT)
}

fn tonality_span(band: &Range<usize>, lines: usize) -> Range<usize> {
	let missing = TONALITY_SPAN.saturating_sub(band.len());
	let start = band.start.saturating_sub(missing / 2);
	start..(start + band.len().max(TONALITY_SPAN)).min(lines)
}

fn signal_to_mask_db(lines: &[f32]) -> f32 {
	let count = lines.len() as f32;
	let energy = lines.iter().map(|x| x * x).sum::<f32>() / count;
	if energy <= 0.0 {
		return NOISE_OFFSET_DB;
	}
	let floor = energy * 1e-6;
	let log_mean =
		lines.iter().map(|x| (x * x).max(floor).ln()).sum::<f32>() / count;
	let flatness_db = 10.0 * (log_mean.exp() / energy).log10();
	let tonality = ((-flatness_db - NOISE_FLATNESS_DB)
		/ TONAL_FLATNESS_RANGE_DB)
		.clamp(0.0, 1.0);
	NOISE_OFFSET_DB + TONAL_EXTRA_DB * tonality
}

#[derive(PartialEq, Zeroize)]
pub(super) struct TransientDetector {
	previous_sample: f32,
	history: [f32; 8],
}

impl TransientDetector {
	pub(super) const EMPTY: Self = Self {
		previous_sample: 0.0,
		history: [0.0; 8],
	};

	pub(super) fn detect(&mut self, samples: &[f32]) -> bool {
		let mut attack = false;
		for block in samples.chunks(SUB_BLOCK) {
			let mut energy = 0.0_f32;
			for &sample in block {
				let high_passed = sample - self.previous_sample;
				self.previous_sample = sample;
				energy += high_passed * high_passed;
			}
			let average =
				self.history.iter().sum::<f32>() / self.history.len() as f32;
			attack |= energy > ATTACK_FLOOR * block.len() as f32
				&& energy > ATTACK_RATIO * average;
			self.history.rotate_left(1);
			self.history[7] = energy;
		}
		attack
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_click_after_silence_is_an_attack_but_a_steady_tone_is_not() {
		let mut detector = TransientDetector::EMPTY;
		let tone: Vec<f32> = (0..4096)
			.map(|n| (n as f32 * 0.07).sin() * 10_000.0)
			.collect();
		assert!(detector.detect(&tone[..1024]));
		for block in tone[1024..].chunks(1024) {
			assert!(!detector.detect(block));
		}

		let mut detector = TransientDetector::EMPTY;
		let mut click = vec![0.0_f32; 1024];
		assert!(!detector.detect(&click));
		click[700] = 20_000.0;
		assert!(detector.detect(&click));
	}

	#[test]
	fn tones_are_given_a_larger_margin_than_noise() {
		let tone = [0.0, 100.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
		let noise = [3.0, -4.0, 5.0, -3.0, 4.0, -5.0, 3.0, 4.0];

		assert!(signal_to_mask_db(&tone) > signal_to_mask_db(&noise) + 10.0);
	}
}

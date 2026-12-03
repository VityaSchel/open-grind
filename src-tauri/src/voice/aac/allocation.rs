use zeroize::Zeroize;

use super::filterbank::LONG;
use super::huffman::{fewest_bits, scalefactor_bits};
use super::layout::{Layout, MAX_BANDS};
use super::psy::Masking;
use super::quantize::{Prepared, Steps};

const CANDIDATES: usize = 48;
const REACH: usize = 6;
const CHOICES: usize = 2 * REACH + 1;
const SIDE_BITS: f32 = 6.0;
const HOLE_PENALTY: f32 = 6.0;

#[derive(PartialEq, Zeroize)]
pub(super) struct Allocation {
	coarsest: [i32; MAX_BANDS],
	count: [usize; MAX_BANDS],
	noise: [[f32; CANDIDATES]; MAX_BANDS],
	bits: [[f32; CANDIDATES]; MAX_BANDS],
	trial: [i32; LONG],
	picked: [usize; MAX_BANDS],
	coded: [bool; MAX_BANDS],
	chain: [usize; MAX_BANDS],
	path_cost: [[f32; CHOICES]; MAX_BANDS],
	path_from: [[u8; CHOICES]; MAX_BANDS],
}

impl Allocation {
	pub(super) const EMPTY: Self = Self {
		coarsest: [0; MAX_BANDS],
		count: [0; MAX_BANDS],
		noise: [[0.0; CANDIDATES]; MAX_BANDS],
		bits: [[0.0; CANDIDATES]; MAX_BANDS],
		trial: [0; LONG],
		picked: [0; MAX_BANDS],
		coded: [false; MAX_BANDS],
		chain: [0; MAX_BANDS],
		path_cost: [[0.0; CHOICES]; MAX_BANDS],
		path_from: [[0; CHOICES]; MAX_BANDS],
	};

	pub(super) fn measure(
		&mut self,
		prepared: &Prepared,
		layout: &Layout,
		steps: &Steps,
	) {
		for group in 0..layout.groups() {
			for band in 0..layout.bands() {
				let index = layout.band_index(group, band);
				let lines = layout.group_band(group, band);
				self.count[index] = 0;
				let Some((finest, coarsest)) =
					prepared.scalefactor_range(lines.clone())
				else {
					continue;
				};
				self.coarsest[index] = coarsest;
				self.count[index] =
					((coarsest - finest).max(0) as usize + 1).min(CANDIDATES);
				for candidate in 0..self.count[index] {
					let values = &mut self.trial[lines.clone()];
					self.noise[index][candidate] = prepared.fill(
						lines.clone(),
						coarsest - candidate as i32,
						steps,
						values,
					);
					self.bits[index][candidate] = fewest_bits(values) as f32;
				}
			}
		}
	}

	pub(super) fn decide(
		&mut self,
		layout: &Layout,
		masking: &Masking,
		bit_cost: f32,
	) {
		let mut links = 0;
		for index in 0..layout.band_count() {
			let mut best = (0, f32::INFINITY);
			for candidate in 0..self.count[index] {
				let cost = self.cost(index, candidate, masking, bit_cost);
				if cost < best.1 {
					best = (candidate, cost);
				}
			}
			self.picked[index] = best.0;
			let hole = HOLE_PENALTY * masking.energies[index]
				/ masking.thresholds[index];
			self.coded[index] = best.1 + bit_cost * SIDE_BITS < hole;
			if self.coded[index] {
				self.chain[links] = index;
				links += 1;
			}
		}
		for link in 0..links {
			self.extend_paths(link, masking, bit_cost);
		}
		self.follow_cheapest_path(links);
	}

	pub(super) fn scalefactor(&self, index: usize) -> Option<i32> {
		self.coded[index].then(|| self.candidate(index, self.picked[index]))
	}

	fn candidate(&self, index: usize, candidate: usize) -> i32 {
		self.coarsest[index] - candidate as i32
	}

	fn cost(
		&self,
		index: usize,
		candidate: usize,
		masking: &Masking,
		bit_cost: f32,
	) -> f32 {
		self.noise[index][candidate] / masking.thresholds[index]
			+ self.bits[index][candidate] * bit_cost
	}

	fn choice(&self, link: usize, choice: usize) -> Option<usize> {
		let index = self.chain[link];
		(self.picked[index] + choice)
			.checked_sub(REACH)
			.filter(|&candidate| candidate < self.count[index])
	}

	fn extend_paths(&mut self, link: usize, masking: &Masking, bit_cost: f32) {
		let index = self.chain[link];
		for choice in 0..CHOICES {
			let mut cheapest = (0, f32::INFINITY);
			if let Some(candidate) = self.choice(link, choice) {
				let own = self.cost(index, candidate, masking, bit_cost);
				let sf = self.candidate(index, candidate);
				cheapest = match link.checked_sub(1) {
					None => (0, own),
					Some(before) => {
						let (from, cost) =
							self.cheapest_step(before, sf, bit_cost);
						(from, own + cost)
					}
				};
			}
			self.path_from[link][choice] = cheapest.0;
			self.path_cost[link][choice] = cheapest.1;
		}
	}

	fn cheapest_step(&self, link: usize, sf: i32, bit_cost: f32) -> (u8, f32) {
		let mut cheapest = (0, f32::INFINITY);
		for choice in 0..CHOICES {
			let Some(candidate) = self.choice(link, choice) else {
				continue;
			};
			let step = sf - self.candidate(self.chain[link], candidate);
			let Some(bits) = scalefactor_bits(step) else {
				continue;
			};
			let cost = self.path_cost[link][choice] + bits as f32 * bit_cost;
			if cost < cheapest.1 {
				cheapest = (choice as u8, cost);
			}
		}
		cheapest
	}

	fn follow_cheapest_path(&mut self, links: usize) {
		let Some(last) = links.checked_sub(1) else {
			return;
		};
		let mut choice = 0;
		for other in 1..CHOICES {
			if self.path_cost[last][other] < self.path_cost[last][choice] {
				choice = other;
			}
		}
		for link in (0..links).rev() {
			let from = usize::from(self.path_from[link][choice]);
			if let Some(candidate) = self.choice(link, choice) {
				self.picked[self.chain[link]] = candidate;
			}
			choice = from;
		}
	}
}

#[cfg(test)]
mod tests {
	use super::super::filterbank::WindowSequence;
	use super::*;

	const BIT_COST: f32 = 0.05;

	struct Frame {
		layout: Layout,
		masking: Masking,
		allocation: Allocation,
	}

	fn measured(threshold: f32) -> Box<Frame> {
		let mut frame = Box::new(Frame {
			layout: Layout::EMPTY,
			masking: Masking::EMPTY,
			allocation: Allocation::EMPTY,
		});
		let mut spectrum = [0.0; LONG];
		let mut noise = 1_u32;
		for (line, value) in spectrum.iter_mut().enumerate() {
			noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
			let level = 1.0 + (line as f32 / 90.0).sin().abs();
			*value = (noise >> 16) as i16 as f32 * level;
		}
		frame.layout.start(WindowSequence::OnlyLong);
		for band in 0..frame.layout.bands() {
			let lines = &spectrum[frame.layout.window_band(band)];
			frame.masking.energies[band] = lines.iter().map(|x| x * x).sum();
			frame.masking.thresholds[band] = threshold * lines.len() as f32;
		}
		let mut prepared = Box::new(Prepared::EMPTY);
		prepared.load(&spectrum, &frame.layout);
		frame
			.allocation
			.measure(&prepared, &frame.layout, &Steps::new());
		frame
	}

	fn total_cost(frame: &Frame, picked: &[usize]) -> f32 {
		let allocation = &frame.allocation;
		let own: f32 = (0..picked.len())
			.map(|band| {
				allocation.cost(band, picked[band], &frame.masking, BIT_COST)
			})
			.sum();
		let steps: f32 = (1..picked.len())
			.map(|band| {
				let step = allocation.candidate(band, picked[band])
					- allocation.candidate(band - 1, picked[band - 1]);
				scalefactor_bits(step).expect("a short step") as f32 * BIT_COST
			})
			.sum();
		own + steps
	}

	#[test]
	fn neighboring_scalefactors_are_chosen_together() {
		let mut frame = measured(1.0e6);
		let bands = frame.layout.bands();
		let alone: Vec<usize> = (0..bands)
			.map(|band| {
				let cost = |candidate: &usize| {
					frame.allocation.cost(
						band,
						*candidate,
						&frame.masking,
						BIT_COST,
					)
				};
				(0..frame.allocation.count[band])
					.min_by(|a, b| cost(a).total_cmp(&cost(b)))
					.expect("a candidate")
			})
			.collect();
		frame
			.allocation
			.decide(&frame.layout, &frame.masking, BIT_COST);

		assert!(frame.allocation.coded[..bands].iter().all(|coded| *coded));
		let together = total_cost(&frame, &frame.allocation.picked[..bands]);
		assert!(together < total_cost(&frame, &alone) * 0.999);

		for band in 0..bands {
			for other in [-1, 1] {
				let mut picked = frame.allocation.picked[..bands].to_vec();
				picked[band] = picked[band].saturating_add_signed(other);
				if picked[band] < frame.allocation.count[band] {
					assert!(
						total_cost(&frame, &picked) >= together * 0.999_999
					);
				}
			}
		}
	}

	#[test]
	fn only_bands_that_would_be_heard_are_coded() {
		let mut frame = measured(1.0e12);
		let bands = frame.layout.bands();
		frame
			.allocation
			.decide(&frame.layout, &frame.masking, BIT_COST);
		for band in 0..bands {
			assert_eq!(frame.allocation.scalefactor(band), None);
		}

		frame.masking.thresholds[7] = 1.0e6;
		frame
			.allocation
			.decide(&frame.layout, &frame.masking, BIT_COST);
		for band in 0..bands {
			let coded = frame.allocation.scalefactor(band).is_some();
			assert_eq!(coded, band == 7);
		}
	}
}

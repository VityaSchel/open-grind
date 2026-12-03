use zeroize::Zeroize;

use super::allocation::Allocation;
use super::bits::BitWriter;
use super::filterbank::{LONG, SHORT_WINDOWS};
use super::huffman::{
	book_bits, largest_magnitude, write_scalefactor_step, write_values,
	MAX_SCALEFACTOR_STEP, SPECTRAL_BOOKS,
};
use super::layout::{Layout, LONG_BANDS, MAX_BANDS};
use super::quantize::{Prepared, Steps, UNITY_SCALEFACTOR};
use super::tns::NoiseShaping;

const ZERO_BOOK: u8 = 0;
const UNCHOSEN_BOOK: u8 = 1;
const BOOK_CHOICES: usize = SPECTRAL_BOOKS + 1;
const IMPOSSIBLE: u32 = u32::MAX;

#[derive(PartialEq, Zeroize)]
pub(super) struct ChannelStream {
	scalefactors: [i32; MAX_BANDS],
	books: [u8; MAX_BANDS],
	values: [i32; LONG],
	cost: [[u32; BOOK_CHOICES]; LONG_BANDS],
	came_from: [[u8; BOOK_CHOICES]; LONG_BANDS],
}

impl ChannelStream {
	pub(super) const EMPTY: Self = Self {
		scalefactors: [0; MAX_BANDS],
		books: [ZERO_BOOK; MAX_BANDS],
		values: [0; LONG],
		cost: [[0; BOOK_CHOICES]; LONG_BANDS],
		came_from: [[0; BOOK_CHOICES]; LONG_BANDS],
	};

	pub(super) fn fill(
		&mut self,
		prepared: &Prepared,
		allocation: &Allocation,
		layout: &Layout,
		steps: &Steps,
	) {
		let mut last = None;
		for group in 0..layout.groups() {
			for band in 0..layout.bands() {
				let index = layout.band_index(group, band);
				self.books[index] = ZERO_BOOK;
				let Some(sf) = allocation.scalefactor(index) else {
					continue;
				};
				let sf = within_reach(sf, last);
				let lines = layout.group_band(group, band);
				let values = &mut self.values[lines.clone()];
				prepared.fill(lines, sf, steps, values);
				if largest_magnitude(values) > 0 {
					self.books[index] = UNCHOSEN_BOOK;
					self.scalefactors[index] = sf;
					last = Some(sf);
				}
			}
		}
		for group in 0..layout.groups() {
			self.choose_books(group, layout);
		}
	}

	fn choose_books(&mut self, group: usize, layout: &Layout) {
		let bands = layout.bands();
		let header = 4 + layout.section_length_bits();
		for band in 0..bands {
			let index = layout.band_index(group, band);
			let values = &self.values[layout.group_band(group, band)];
			let largest = largest_magnitude(values);
			let (cheapest, cheapest_cost) = match band {
				0 => (ZERO_BOOK, 0),
				_ => cheapest_book(&self.cost[band - 1]),
			};
			for book in 0..BOOK_CHOICES {
				let bits = match (self.books[index], book) {
					(ZERO_BOOK, 0) => 0,
					(ZERO_BOOK, _) => IMPOSSIBLE,
					_ => book_bits(book, values, largest).unwrap_or(IMPOSSIBLE),
				};
				let opened =
					cheapest_cost.saturating_add(header).saturating_add(bits);
				let continued = match band {
					0 => IMPOSSIBLE,
					_ => self.cost[band - 1][book].saturating_add(bits),
				};
				self.cost[band][book] = continued.min(opened);
				self.came_from[band][book] = if continued <= opened {
					book as u8
				} else {
					cheapest
				};
			}
		}
		let (mut book, _) = cheapest_book(&self.cost[bands - 1]);
		for band in (0..bands).rev() {
			self.books[layout.band_index(group, band)] = book;
			book = self.came_from[band][usize::from(book)];
		}
	}

	pub(super) fn write(
		&self,
		layout: &Layout,
		shaping: &NoiseShaping,
		writer: &mut BitWriter,
	) {
		let global_gain = self.global_gain(layout);
		writer.write(global_gain as u32, 8);
		write_window_info(layout, writer);
		self.write_sections(layout, writer);
		self.write_scalefactors(layout, global_gain, writer);
		let pulses = false;
		writer.write_bool(pulses);
		shaping.write(writer);
		let gain_control = false;
		writer.write_bool(gain_control);
		for group in 0..layout.groups() {
			for band in 0..layout.bands() {
				let book = self.books[layout.band_index(group, band)];
				let values = &self.values[layout.group_band(group, band)];
				write_values(usize::from(book), values, writer);
			}
		}
	}

	fn global_gain(&self, layout: &Layout) -> i32 {
		self.books[..layout.band_count()]
			.iter()
			.zip(&self.scalefactors)
			.find(|(&book, _)| book != ZERO_BOOK)
			.map_or(UNITY_SCALEFACTOR, |(_, &sf)| sf)
	}

	fn write_sections(&self, layout: &Layout, writer: &mut BitWriter) {
		let length_bits = layout.section_length_bits();
		let escape = (1_u32 << length_bits) - 1;
		let books = &self.books[..layout.band_count()];
		for group in books.chunks_exact(layout.bands()) {
			for section in group.chunk_by(|a, b| a == b) {
				writer.write(u32::from(section[0]), 4);
				let mut length = section.len() as u32;
				while length >= escape {
					writer.write(escape, length_bits);
					length -= escape;
				}
				writer.write(length, length_bits);
			}
		}
	}

	fn write_scalefactors(
		&self,
		layout: &Layout,
		global_gain: i32,
		writer: &mut BitWriter,
	) {
		let mut last = global_gain;
		for (&book, &sf) in self.books[..layout.band_count()]
			.iter()
			.zip(&self.scalefactors)
		{
			if book != ZERO_BOOK {
				write_scalefactor_step(sf - last, writer);
				last = sf;
			}
		}
	}
}

fn within_reach(sf: i32, last: Option<i32>) -> i32 {
	last.map_or(sf, |last| {
		sf.clamp(last - MAX_SCALEFACTOR_STEP, last + MAX_SCALEFACTOR_STEP)
	})
}

fn write_window_info(layout: &Layout, writer: &mut BitWriter) {
	writer.write_bool(false);
	writer.write(layout.sequence() as u32, 2);
	writer.write_bool(false);
	if layout.is_short() {
		writer.write(layout.bands() as u32, 4);
		writer.write(layout.grouping_bits(), SHORT_WINDOWS as u32 - 1);
	} else {
		writer.write(layout.bands() as u32, 6);
		writer.write_bool(false);
	}
}

fn cheapest_book(costs: &[u32; BOOK_CHOICES]) -> (u8, u32) {
	let mut best = (0, costs[0]);
	for (book, &cost) in costs.iter().enumerate().skip(1) {
		if cost < best.1 {
			best = (book as u8, cost);
		}
	}
	best
}

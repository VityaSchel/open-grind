use std::ops::Range;

use zeroize::Zeroize;

use super::filterbank::{WindowSequence, LONG, SHORT, SHORT_WINDOWS};
use super::tables::{SWB_OFFSET_16K_LONG, SWB_OFFSET_16K_SHORT};

pub(super) const LONG_BANDS: usize = 42;
pub(super) const SHORT_BANDS: usize = 15;
pub(super) const MAX_BANDS: usize = SHORT_BANDS * SHORT_WINDOWS;

const LONG_CUTOFF: usize = 960;
const SHORT_CUTOFF: usize = LONG_CUTOFF / SHORT_WINDOWS;

#[derive(PartialEq, Zeroize)]
pub(super) struct Layout {
	sequence: WindowSequence,
	groups: usize,
	group_windows: [usize; SHORT_WINDOWS],
}

impl Layout {
	pub(super) const EMPTY: Self = Self {
		sequence: WindowSequence::OnlyLong,
		groups: 0,
		group_windows: [0; SHORT_WINDOWS],
	};

	pub(super) fn start(&mut self, sequence: WindowSequence) {
		self.sequence = sequence;
		self.group_windows = [0; SHORT_WINDOWS];
		self.group_windows[0] = 1;
		self.groups = 1;
	}

	pub(super) fn extend_group(&mut self) {
		self.group_windows[self.groups - 1] += 1;
	}

	pub(super) fn begin_group(&mut self) {
		self.group_windows[self.groups] = 1;
		self.groups += 1;
	}

	pub(super) fn sequence(&self) -> WindowSequence {
		self.sequence
	}

	pub(super) fn is_short(&self) -> bool {
		self.sequence == WindowSequence::EightShort
	}

	pub(super) fn window_lines(&self) -> usize {
		if self.is_short() {
			SHORT
		} else {
			LONG
		}
	}

	pub(super) fn cutoff(&self) -> usize {
		if self.is_short() {
			SHORT_CUTOFF
		} else {
			LONG_CUTOFF
		}
	}

	pub(super) fn bands(&self) -> usize {
		if self.is_short() {
			SHORT_BANDS
		} else {
			LONG_BANDS
		}
	}

	pub(super) fn groups(&self) -> usize {
		self.groups
	}

	pub(super) fn band_count(&self) -> usize {
		self.groups * self.bands()
	}

	pub(super) fn band_index(&self, group: usize, band: usize) -> usize {
		group * self.bands() + band
	}

	pub(super) fn group_len(&self, group: usize) -> usize {
		self.group_windows[group]
	}

	pub(super) fn windows_before(&self, group: usize) -> usize {
		self.group_windows[..group].iter().sum()
	}

	pub(super) fn window_band(&self, band: usize) -> Range<usize> {
		let offsets: &[u16] = if self.is_short() {
			&SWB_OFFSET_16K_SHORT
		} else {
			&SWB_OFFSET_16K_LONG
		};
		usize::from(offsets[band])..usize::from(offsets[band + 1])
	}

	pub(super) fn group_band(&self, group: usize, band: usize) -> Range<usize> {
		let base = self.windows_before(group) * self.window_lines();
		let windows = self.group_len(group);
		let lines = self.window_band(band);
		base + lines.start * windows..base + lines.end * windows
	}

	pub(super) fn section_length_bits(&self) -> u32 {
		if self.is_short() {
			3
		} else {
			5
		}
	}

	pub(super) fn grouping_bits(&self) -> u32 {
		let mut bits = 0;
		for &windows in &self.group_windows[..self.groups] {
			bits = (bits << windows) | ((1 << (windows - 1)) - 1);
		}
		bits
	}
}

#[cfg(test)]
pub(super) fn grouped(windows: &[usize]) -> Layout {
	let mut layout = Layout::EMPTY;
	layout.start(WindowSequence::EightShort);
	for (group, &count) in windows.iter().enumerate() {
		if group > 0 {
			layout.begin_group();
		}
		for _ in 1..count {
			layout.extend_group();
		}
	}
	layout
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn grouping_bits_mark_the_windows_that_join_the_one_before() {
		assert_eq!(grouped(&[8]).grouping_bits(), 0b111_1111);
		assert_eq!(grouped(&[1; 8]).grouping_bits(), 0);
		assert_eq!(grouped(&[3, 1, 4]).grouping_bits(), 0b110_0111);
	}

	#[test]
	fn grouped_bands_tile_the_spectrum_without_gaps() {
		let layout = grouped(&[3, 1, 4]);
		let mut next = 0;
		for group in 0..layout.groups() {
			for band in 0..layout.bands() {
				let lines = layout.group_band(group, band);
				assert_eq!(lines.start, next);
				next = lines.end;
			}
		}
		assert_eq!(next, LONG);
	}

	#[test]
	fn the_same_bandwidth_is_kept_whether_windows_are_long_or_short() {
		let mut long = Layout::EMPTY;
		long.start(WindowSequence::OnlyLong);
		let short = grouped(&[8]);
		let hertz =
			|layout: &Layout| layout.cutoff() * 8_000 / layout.window_lines();

		assert_eq!(hertz(&long), 7_500);
		assert_eq!(hertz(&short), 7_500);
		assert_eq!(long.window_band(LONG_BANDS - 1).end, long.cutoff());
		assert!(short.window_band(SHORT_BANDS - 1).end >= short.cutoff());
	}
}

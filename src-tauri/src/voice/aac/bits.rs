use zeroize::Zeroize;

pub(super) const MAX_FRAME_BYTES: usize = 768;

#[derive(PartialEq, Zeroize)]
pub(super) struct BitWriter {
	bytes: [u8; MAX_FRAME_BYTES],
	written: usize,
	accumulator: u64,
	pending: u32,
}

impl BitWriter {
	pub(super) const EMPTY: Self = Self {
		bytes: [0; MAX_FRAME_BYTES],
		written: 0,
		accumulator: 0,
		pending: 0,
	};

	pub(super) fn clear(&mut self) {
		self.written = 0;
		self.accumulator = 0;
		self.pending = 0;
	}

	pub(super) fn write(&mut self, value: u32, count: u32) {
		let masked = u64::from(value) & ((1_u64 << count) - 1);
		self.accumulator = (self.accumulator << count) | masked;
		self.pending += count;
		while self.pending >= 8 {
			self.pending -= 8;
			if let Some(slot) = self.bytes.get_mut(self.written) {
				*slot = (self.accumulator >> self.pending) as u8;
			}
			self.written += 1;
		}
		self.accumulator &= (1_u64 << self.pending) - 1;
	}

	pub(super) fn write_bool(&mut self, value: bool) {
		self.write(u32::from(value), 1);
	}

	pub(super) fn bit_len(&self) -> usize {
		self.written * 8 + self.pending as usize
	}

	pub(super) fn byte_align(&mut self) {
		let remainder = self.pending % 8;
		if remainder != 0 {
			self.write(0, 8 - remainder);
		}
	}

	pub(super) fn bytes(&self) -> &[u8] {
		&self.bytes[..self.written.min(MAX_FRAME_BYTES)]
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_most_significant_bit_is_written_first_across_byte_boundaries() {
		let mut writer = BitWriter::EMPTY;
		writer.write(0b101, 3);
		writer.write(0x1ff, 9);
		writer.write_bool(true);

		assert_eq!(writer.bit_len(), 13);

		writer.byte_align();
		assert_eq!(writer.bytes(), [0xbf, 0xf8]);
	}

	#[test]
	fn full_32_bit_values_are_written() {
		let mut writer = BitWriter::EMPTY;
		writer.write(1, 1);
		writer.write(0xdead_beef, 32);
		writer.byte_align();

		assert_eq!(writer.bit_len(), 40);
		assert_eq!(writer.bytes(), [0xef, 0x56, 0xdf, 0x77, 0x80]);
	}

	#[test]
	fn bits_past_the_largest_frame_are_counted_but_not_kept() {
		let mut writer = BitWriter::EMPTY;
		for _ in 0..MAX_FRAME_BYTES + 10 {
			writer.write(0xff, 8);
		}

		assert_eq!(writer.bit_len(), (MAX_FRAME_BYTES + 10) * 8);
		assert_eq!(writer.bytes().len(), MAX_FRAME_BYTES);
	}

	#[test]
	fn a_cleared_writer_starts_over() {
		let mut writer = BitWriter::EMPTY;
		writer.write(0xfff, 12);
		writer.clear();
		writer.write(0x12, 8);

		assert_eq!(writer.bit_len(), 8);
		assert_eq!(writer.bytes(), [0x12]);
	}
}

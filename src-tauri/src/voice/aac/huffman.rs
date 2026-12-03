use super::bits::BitWriter;
use super::tables::*;

pub(super) const SPECTRAL_BOOKS: usize = 11;
pub(super) const MAX_MAGNITUDE: u32 = 8191;
pub(super) const MAX_SCALEFACTOR_STEP: i32 = 60;

const ESCAPED: u32 = 16;

struct Book {
	codes: &'static [(u32, u8)],
	tuple: usize,
	signed: bool,
	largest: u32,
}

const fn book(
	codes: &'static [(u32, u8)],
	tuple: usize,
	signed: bool,
	largest: u32,
) -> Book {
	Book {
		codes,
		tuple,
		signed,
		largest,
	}
}

static BOOKS: [Book; SPECTRAL_BOOKS] = [
	book(&SPECTRUM_CODEBOOK1, 4, true, 1),
	book(&SPECTRUM_CODEBOOK2, 4, true, 1),
	book(&SPECTRUM_CODEBOOK3, 4, false, 2),
	book(&SPECTRUM_CODEBOOK4, 4, false, 2),
	book(&SPECTRUM_CODEBOOK5, 2, true, 4),
	book(&SPECTRUM_CODEBOOK6, 2, true, 4),
	book(&SPECTRUM_CODEBOOK7, 2, false, 7),
	book(&SPECTRUM_CODEBOOK8, 2, false, 7),
	book(&SPECTRUM_CODEBOOK9, 2, false, 12),
	book(&SPECTRUM_CODEBOOK10, 2, false, 12),
	book(&SPECTRUM_CODEBOOK11, 2, false, ESCAPED),
];

impl Book {
	fn fits(&self, largest: u32) -> bool {
		self.largest == ESCAPED || largest <= self.largest
	}

	fn code(&self, values: &[i32]) -> (u32, u8) {
		let index = if self.signed {
			let modulo = 2 * self.largest as i32 + 1;
			values.iter().fold(0, |index, &value| {
				index * modulo + value + self.largest as i32
			}) as usize
		} else {
			let modulo = self.largest + 1;
			values.iter().fold(0, |index, &value| {
				index * modulo + value.unsigned_abs().min(self.largest)
			}) as usize
		};
		self.codes[index]
	}

	fn bits(&self, values: &[i32]) -> u32 {
		let mut bits = values
			.chunks_exact(self.tuple)
			.map(|tuple| u32::from(self.code(tuple).1))
			.sum();
		if !self.signed {
			bits += values.iter().filter(|&&value| value != 0).count() as u32;
		}
		if self.largest == ESCAPED {
			bits += values
				.iter()
				.map(|value| escape_bits(value.unsigned_abs()))
				.sum::<u32>();
		}
		bits
	}

	fn write(&self, values: &[i32], writer: &mut BitWriter) {
		for tuple in values.chunks_exact(self.tuple) {
			let (code, length) = self.code(tuple);
			writer.write(code, u32::from(length));
			if self.signed {
				continue;
			}
			for &value in tuple.iter().filter(|&&value| value != 0) {
				writer.write_bool(value < 0);
			}
			if self.largest == ESCAPED {
				for &value in tuple {
					write_escape(value.unsigned_abs(), writer);
				}
			}
		}
	}
}

fn escape_bits(magnitude: u32) -> u32 {
	if magnitude < ESCAPED {
		return 0;
	}
	2 * magnitude.ilog2() - 3
}

fn write_escape(magnitude: u32, writer: &mut BitWriter) {
	if magnitude < ESCAPED {
		return;
	}
	let exponent = magnitude.ilog2();
	let ones = exponent - 4;
	writer.write((1 << ones) - 1, ones);
	writer.write(0, 1);
	writer.write(magnitude - (1 << exponent), exponent);
}

pub(super) fn largest_magnitude(values: &[i32]) -> u32 {
	values.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0)
}

pub(super) fn book_bits(
	number: usize,
	values: &[i32],
	largest: u32,
) -> Option<u32> {
	let book = BOOKS.get(number.checked_sub(1)?)?;
	book.fits(largest).then(|| book.bits(values))
}

pub(super) fn fewest_bits(values: &[i32]) -> u32 {
	let first = match largest_magnitude(values) {
		0 => return 0,
		1 => 0,
		2 => 2,
		3..=4 => 4,
		5..=7 => 6,
		8..=12 => 8,
		_ => return BOOKS[10].bits(values),
	};
	let [a, b] = [first, first + 1].map(|book| BOOKS[book].bits(values));
	a.min(b)
}

pub(super) fn write_values(
	number: usize,
	values: &[i32],
	writer: &mut BitWriter,
) {
	let book = number.checked_sub(1).and_then(|index| BOOKS.get(index));
	if let Some(book) = book {
		book.write(values, writer);
	}
}

fn scalefactor_code(step: i32) -> Option<(u32, u8)> {
	let index = usize::try_from(step + MAX_SCALEFACTOR_STEP).ok()?;
	SCALEFACTOR_CODEBOOK.get(index).copied()
}

pub(super) fn scalefactor_bits(step: i32) -> Option<u32> {
	scalefactor_code(step).map(|(_, length)| u32::from(length))
}

pub(super) fn write_scalefactor_step(step: i32, writer: &mut BitWriter) {
	if let Some((code, length)) = scalefactor_code(step) {
		writer.write(code, u32::from(length));
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn escape_sequences_cover_the_full_magnitude_range() {
		for magnitude in [16, 17, 31, 32, 1000, MAX_MAGNITUDE] {
			let mut writer = BitWriter::EMPTY;
			write_escape(magnitude, &mut writer);
			assert_eq!(writer.bit_len() as u32, escape_bits(magnitude));
		}

		let mut writer = BitWriter::EMPTY;
		write_escape(35, &mut writer);
		writer.byte_align();
		assert_eq!(writer.bytes(), [0b1000_0110]);
	}

	#[test]
	fn every_book_counts_the_bits_it_writes() {
		let values: [i32; 20] = [
			1, -1, 0, 1, 0, 0, 0, -1, 2, 0, -2, 1, 4, -3, 5, -7, 12, -11, 20,
			-300,
		];
		for number in 1..=SPECTRAL_BOOKS {
			let book = &BOOKS[number - 1];
			let usable = values
				.iter()
				.take_while(|value| book.fits(value.unsigned_abs()))
				.count();
			let values = &values[..usable / book.tuple * book.tuple];
			assert!(values.len() >= 8);
			let mut writer = BitWriter::EMPTY;
			write_values(number, values, &mut writer);
			assert_eq!(
				Some(writer.bit_len() as u32),
				book_bits(number, values, largest_magnitude(values)),
				"book {number}"
			);
		}
	}

	#[test]
	fn a_book_is_never_offered_values_it_cannot_carry() {
		for (number, largest) in
			[(1, 1), (2, 1), (4, 2), (6, 4), (8, 7), (10, 12)]
		{
			let fitting = [largest as i32; 4];
			let too_large = [largest as i32 + 1; 4];
			assert!(book_bits(number, &fitting, largest).is_some());
			assert!(book_bits(number, &too_large, largest + 1).is_none());
		}
		let extreme = [MAX_MAGNITUDE as i32; 4];
		assert!(book_bits(11, &extreme, MAX_MAGNITUDE).is_some());
		assert!(book_bits(0, &[0; 4], 0).is_none());
		assert!(book_bits(12, &[0; 4], 0).is_none());
	}

	#[test]
	fn the_fewest_bits_are_those_of_the_better_tightest_book() {
		for largest in [1, 2, 4, 7, 12, 13, 400] {
			let values = [largest, 0, -1, 0, 1, 0, -largest, 1];
			let best = (1..=SPECTRAL_BOOKS)
				.filter_map(|number| book_bits(number, &values, largest as u32))
				.take(2)
				.min();
			assert_eq!(Some(fewest_bits(&values)), best, "{largest}");
		}
		assert_eq!(fewest_bits(&[0; 8]), 0);
	}

	#[test]
	fn scalefactor_steps_beyond_sixty_cannot_be_written() {
		assert_eq!(scalefactor_bits(0), Some(1));
		assert!(scalefactor_bits(60).is_some());
		assert!(scalefactor_bits(-60).is_some());
		assert!(scalefactor_bits(61).is_none());
		assert!(scalefactor_bits(-61).is_none());
	}
}

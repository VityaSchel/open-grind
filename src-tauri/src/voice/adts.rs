use zeroize::{Zeroize, Zeroizing};

const CHUNK_BYTES: usize = 16_384;
const HEADER_BYTES: usize = 7;

struct Chunk(Box<[u8; CHUNK_BYTES]>);

impl Chunk {
	fn blank() -> Self {
		Self(Box::new([0; CHUNK_BYTES]))
	}
}

impl Drop for Chunk {
	fn drop(&mut self) {
		self.0.zeroize();
	}
}

#[derive(Default)]
pub struct AdtsFrames {
	chunks: Vec<Chunk>,
	len: usize,
}

impl AdtsFrames {
	pub fn new() -> Self {
		Self::default()
	}

	pub fn push_frame(&mut self, access_unit: &[u8]) {
		let len = HEADER_BYTES + access_unit.len();
		self.append(&[
			0xFF,
			0xF1,
			0x60,
			0x40 | (len >> 11) as u8,
			(len >> 3) as u8,
			((len & 7) as u8) << 5 | 0x1F,
			0xFC,
		]);
		self.append(access_unit);
	}

	pub fn byte_len(&self) -> usize {
		self.len
	}

	pub fn into_bytes(self) -> Zeroizing<Vec<u8>> {
		let mut bytes = Zeroizing::new(Vec::with_capacity(self.byte_len()));
		for chunk in &self.chunks {
			let wanted = (self.len - bytes.len()).min(CHUNK_BYTES);
			bytes.extend_from_slice(&chunk.0[..wanted]);
		}
		bytes
	}

	fn append(&mut self, mut bytes: &[u8]) {
		while !bytes.is_empty() {
			let used = self.len % CHUNK_BYTES;
			if used == 0 {
				self.chunks.push(Chunk::blank());
			}
			let Some(chunk) = self.chunks.last_mut() else {
				return;
			};
			let (now, later) =
				bytes.split_at(bytes.len().min(CHUNK_BYTES - used));
			chunk.0[used..used + now.len()].copy_from_slice(now);
			self.len += now.len();
			bytes = later;
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_header_announces_mono_16_khz_aac_lc_and_the_frame_length() {
		let mut frames = AdtsFrames::new();
		frames.push_frame(&[0xAB; 300]);
		let bytes = frames.into_bytes();

		assert_eq!(
			bytes[..8],
			[0xFF, 0xF1, 0x60, 0x40, 0x26, 0x7F, 0xFC, 0xAB]
		);
		assert_eq!(bytes.len(), 307);
	}

	#[test]
	fn the_longest_frame_length_is_spread_over_three_header_bytes() {
		let mut frames = AdtsFrames::new();
		frames.push_frame(&[0; 8191 - HEADER_BYTES]);
		let bytes = frames.into_bytes();

		assert_eq!(bytes[3..6], [0x43, 0xFF, 0xFF]);
	}

	#[test]
	fn no_frames_make_no_bytes() {
		assert_eq!(AdtsFrames::new().byte_len(), 0);
		assert!(AdtsFrames::new().into_bytes().is_empty());
	}

	#[test]
	fn frames_that_straddle_chunks_come_out_whole_and_in_order() {
		let mut frames = AdtsFrames::new();
		let mut expected = Vec::new();
		for number in 0..200_usize {
			let unit = vec![number as u8; 1 + (number * 37) % 768];
			frames.push_frame(&unit);
			let len = unit.len() + HEADER_BYTES;
			expected.extend_from_slice(&[0xFF, 0xF1, 0x60, 0x40]);
			expected.extend_from_slice(&[
				(len >> 3) as u8,
				((len & 7) as u8) << 5 | 0x1F,
				0xFC,
			]);
			expected.extend_from_slice(&unit);
		}

		assert!(frames.chunks.len() > 2);
		assert_eq!(frames.byte_len(), expected.len());
		assert_eq!(*frames.into_bytes(), expected);
	}

	#[test]
	fn the_chunks_never_move_while_frames_are_added() {
		let mut frames = AdtsFrames::new();
		frames.push_frame(&[7; 100]);
		let first = frames.chunks[0].0.as_ptr();
		for _ in 0..2_000 {
			frames.push_frame(&[9; 256]);
		}

		assert!(frames.chunks.len() > 16);
		assert_eq!(frames.chunks[0].0.as_ptr(), first);
		assert_eq!(frames.chunks[0].0[HEADER_BYTES], 7);
	}

	#[test]
	fn the_assembled_bytes_are_allocated_once_at_their_exact_size() {
		let mut frames = AdtsFrames::new();
		for _ in 0..300 {
			frames.push_frame(&[5; 256]);
		}
		let expected = frames.byte_len();
		let bytes = frames.into_bytes();

		assert_eq!(bytes.len(), expected);
		assert_eq!(bytes.capacity(), expected);
	}
}

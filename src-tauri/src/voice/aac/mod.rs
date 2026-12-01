mod allocation;
mod bits;
mod filterbank;
mod huffman;
mod layout;
mod psy;
mod quantize;
mod stream;
mod tables;
#[cfg(test)]
mod tests;
mod tns;

use zeroize::{Zeroize, ZeroizeOnDrop};

use super::adts::AdtsFrames;
use allocation::Allocation;
use bits::{BitWriter, MAX_FRAME_BYTES};
use filterbank::{
	FilterBank, TransformScratch, WindowSequence, LONG, SHORT, SHORT_OFFSET,
};
use layout::Layout;
use psy::{BandModel, Masking, TransientDetector};
use quantize::{Prepared, Steps};
use stream::ChannelStream;
use tns::NoiseShaping;

const LOOKAHEAD: usize = 3 * LONG;
const ATTACK_START: usize = SHORT_OFFSET + SHORT;
const FRAME_BITS: usize = 2048;
const RESERVOIR_BITS: usize = 1024;
const START_QUALITY_DB: f32 = -12.0;
const QUALITY_GAIN_DB: f32 = 1.0;
const FINEST_QUALITY_DB: f32 = -30.0;
const MIN_QUALITY_DB: f32 = -24.0;
const MAX_QUALITY_DB: f32 = 60.0;
const QUALITY_PRECISION_DB: f32 = 0.25;
const QUALITY_LEAP_DB: f32 = 24.0;
const SINGLE_CHANNEL_ELEMENT: u32 = 0;
const FILL_ELEMENT: u32 = 6;
const FILL_HEADER_BITS: usize = 7;
const ESCAPED_FILL: usize = 15;
const MAX_FILL_ESCAPE: usize = 255;
const END_ELEMENT: u32 = 7;
const END_BITS: usize = 3;

const _: () = assert!(FRAME_BITS + RESERVOIR_BITS <= 8 * MAX_FRAME_BYTES);

struct Tables {
	bank: FilterBank,
	long: BandModel,
	short: BandModel,
	steps: Steps,
}

impl Tables {
	fn new() -> Self {
		let bank = FilterBank::new();
		Self {
			long: BandModel::new(&bank, WindowSequence::OnlyLong),
			short: BandModel::new(&bank, WindowSequence::EightShort),
			steps: Steps::new(),
			bank,
		}
	}
}

#[derive(PartialEq, Zeroize, ZeroizeOnDrop)]
struct State {
	input: [f32; LOOKAHEAD],
	filled: usize,
	received: u64,
	encoded: u64,
	detector: TransientDetector,
	short_next: bool,
	previous: WindowSequence,
	transform: TransformScratch,
	spectrum: [f32; LONG],
	layout: Layout,
	masking: Masking,
	shaping: NoiseShaping,
	prepared: Prepared,
	allocation: Allocation,
	stream: ChannelStream,
	writer: BitWriter,
	reservoir: usize,
	quality_db: f32,
}

impl State {
	const EMPTY: Self = Self {
		input: [0.0; LOOKAHEAD],
		filled: 0,
		received: 0,
		encoded: 0,
		detector: TransientDetector::EMPTY,
		short_next: false,
		previous: WindowSequence::OnlyLong,
		transform: TransformScratch::EMPTY,
		spectrum: [0.0; LONG],
		layout: Layout::EMPTY,
		masking: Masking::EMPTY,
		shaping: NoiseShaping::EMPTY,
		prepared: Prepared::EMPTY,
		allocation: Allocation::EMPTY,
		stream: ChannelStream::EMPTY,
		writer: BitWriter::EMPTY,
		reservoir: 0,
		quality_db: 0.0,
	};

	fn start(&mut self) {
		self.filled = LONG;
		self.reservoir = RESERVOIR_BITS / 2;
		self.quality_db = START_QUALITY_DB;
	}

	fn encode_block(&mut self, tables: &Tables) {
		if self.encoded == 0 {
			self.short_next = self.detect_attack(0);
		}
		let short = self.short_next;
		self.short_next = self.detect_attack(1);
		self.previous =
			WindowSequence::choose(self.previous, short, self.short_next);
		self.analyze(tables);
		self.fit_budget(tables);
		self.pad_and_end();
		self.encoded += 1;
		self.input.copy_within(LONG.., 0);
		self.input[LOOKAHEAD - LONG..].zeroize();
		self.filled = LOOKAHEAD - LONG;
	}

	fn detect_attack(&mut self, block: usize) -> bool {
		let start = block * LONG + ATTACK_START;
		self.detector.detect(&self.input[start..start + LONG])
	}

	fn analyze(&mut self, tables: &Tables) {
		self.layout.start(self.previous);
		tables.bank.analyze(
			&self.input[..2 * LONG],
			self.previous,
			&mut self.transform,
			&mut self.spectrum,
		);
		let cutoff = self.layout.cutoff();
		for window in self.spectrum.chunks_exact_mut(self.layout.window_lines())
		{
			window[cutoff..].fill(0.0);
		}
		let model = if self.layout.is_short() {
			&tables.short
		} else {
			&tables.long
		};
		self.masking
			.analyze(&self.spectrum, model, &mut self.layout);
		self.shaping
			.shape(&mut self.spectrum, &self.layout, &mut self.masking);
		self.prepared.load(&self.spectrum, &self.layout);
		self.allocation
			.measure(&self.prepared, &self.layout, &tables.steps);
	}

	fn fit_budget(&mut self, tables: &Tables) {
		let available = FRAME_BITS + self.reservoir;
		let least = available.saturating_sub(RESERVOIR_BITS);
		let used = self.attempt(self.quality_db, tables);
		if used > available {
			let mut low = self.quality_db;
			let mut high = low + QUALITY_LEAP_DB;
			while self.attempt(high, tables) > available {
				low = high;
				high += QUALITY_LEAP_DB;
			}
			self.finest_attempt(low, high, available, tables);
		} else if used < least {
			let finest = FINEST_QUALITY_DB;
			if self.attempt(finest, tables) > least {
				self.finest_attempt(finest, self.quality_db, least, tables);
			}
		}
	}

	fn finest_attempt(
		&mut self,
		mut low: f32,
		mut high: f32,
		most: usize,
		tables: &Tables,
	) {
		while high - low > QUALITY_PRECISION_DB {
			let middle = (low + high) / 2.0;
			if self.attempt(middle, tables) <= most {
				high = middle;
			} else {
				low = middle;
			}
		}
		self.attempt(high, tables);
	}

	fn attempt(&mut self, quality_db: f32, tables: &Tables) -> usize {
		let bit_cost = 10_f32.powf(quality_db / 10.0);
		self.allocation
			.decide(&self.layout, &self.masking, bit_cost);
		self.stream.fill(
			&self.prepared,
			&self.allocation,
			&self.layout,
			&tables.steps,
		);
		self.writer.clear();
		self.writer.write(SINGLE_CHANNEL_ELEMENT, 3);
		self.writer.write(0, 4);
		self.stream
			.write(&self.layout, &self.shaping, &mut self.writer);
		(self.writer.bit_len() + END_BITS).next_multiple_of(8)
	}

	fn pad_and_end(&mut self) {
		let available = FRAME_BITS + self.reservoir;
		let end = available.saturating_sub(RESERVOIR_BITS);
		let unpadded = self.writer.bit_len() + END_BITS;
		write_fill(end.saturating_sub(unpadded), &mut self.writer);
		self.writer.write(END_ELEMENT, END_BITS as u32);
		self.writer.byte_align();
		self.reservoir = available
			.saturating_sub(self.writer.bit_len())
			.min(RESERVOIR_BITS);
		let missing = RESERVOIR_BITS as f32 / 2.0 - self.reservoir as f32;
		self.quality_db = (self.quality_db
			+ QUALITY_GAIN_DB * missing / FRAME_BITS as f32)
			.clamp(MIN_QUALITY_DB, MAX_QUALITY_DB);
	}
}

fn write_fill(bits: usize, writer: &mut BitWriter) {
	let end = writer.bit_len() + bits;
	while let Some(body) =
		(end - writer.bit_len()).checked_sub(FILL_HEADER_BITS)
	{
		write_fill_element(body / 8, writer);
	}
}

fn write_fill_element(body_bytes: usize, writer: &mut BitWriter) {
	writer.write(FILL_ELEMENT, 3);
	let payload_bytes = match body_bytes.checked_sub(ESCAPED_FILL) {
		None => {
			writer.write(body_bytes as u32, 4);
			body_bytes
		}
		Some(wanted) => {
			let escape = wanted.min(MAX_FILL_ESCAPE);
			writer.write(ESCAPED_FILL as u32, 4);
			writer.write(escape as u32, 8);
			ESCAPED_FILL + escape - 1
		}
	};
	for _ in 0..payload_bytes {
		writer.write(0, 8);
	}
}

pub struct AacEncoder {
	state: Box<State>,
	tables: Box<Tables>,
}

impl AacEncoder {
	pub fn new() -> Self {
		let mut state = Box::new(State::EMPTY);
		state.start();
		Self {
			state,
			tables: Box::new(Tables::new()),
		}
	}

	pub fn push(&mut self, pcm: &[i16], frames: &mut AdtsFrames) {
		self.state.received += pcm.len() as u64;
		let mut rest = pcm;
		while !rest.is_empty() {
			let filled = self.state.filled;
			let (now, later) =
				rest.split_at(rest.len().min(LOOKAHEAD - filled));
			let target = &mut self.state.input[filled..filled + now.len()];
			for (slot, &sample) in target.iter_mut().zip(now) {
				*slot = f32::from(sample);
			}
			self.state.filled += now.len();
			if self.state.filled == LOOKAHEAD {
				self.emit(frames);
			}
			rest = later;
		}
	}

	pub fn finish(mut self, frames: &mut AdtsFrames) {
		let wanted = self.state.received.div_ceil(LONG as u64) + 1;
		while self.state.encoded < wanted {
			self.emit(frames);
		}
	}

	fn emit(&mut self, frames: &mut AdtsFrames) {
		self.state.encode_block(&self.tables);
		frames.push_frame(self.state.writer.bytes());
	}
}

impl Default for AacEncoder {
	fn default() -> Self {
		Self::new()
	}
}

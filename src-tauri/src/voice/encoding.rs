use zeroize::Zeroizing;

use super::aac::AacEncoder;
use super::adts::AdtsFrames;

pub(super) trait Encoder: Send {
	fn push(&mut self, pcm: &[i16]);

	fn finish(self: Box<Self>) -> Zeroizing<Vec<u8>>;
}

pub(super) struct AdtsEncoder {
	encoder: AacEncoder,
	frames: AdtsFrames,
}

impl AdtsEncoder {
	pub(super) fn boxed() -> Box<dyn Encoder> {
		Box::new(Self {
			encoder: AacEncoder::new(),
			frames: AdtsFrames::new(),
		})
	}
}

impl Encoder for AdtsEncoder {
	fn push(&mut self, pcm: &[i16]) {
		self.encoder.push(pcm, &mut self.frames);
	}

	fn finish(self: Box<Self>) -> Zeroizing<Vec<u8>> {
		let Self {
			encoder,
			mut frames,
		} = *self;
		encoder.finish(&mut frames);
		frames.into_bytes()
	}
}

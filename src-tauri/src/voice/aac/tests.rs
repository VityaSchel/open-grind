use std::f64::consts::TAU;
use std::io::Cursor;

use symphonia::core::codecs::audio::well_known::CODEC_ID_AAC;
use symphonia::core::codecs::audio::AudioCodecParameters;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::TrackType;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::packet::Packet;
use symphonia::core::units::{Duration, Timestamp};

use super::*;

const SAMPLE_RATE: usize = 16_000;
const PRIMING: usize = LONG;
const HEADER_BYTES: usize = 7;
const MONO_16_KHZ_AAC_LC: [u8; 2] = [0x14, 0x08];

fn encode_in_chunks(pcm: &[i16], chunk: usize) -> Vec<u8> {
	let mut frames = AdtsFrames::new();
	let mut encoder = AacEncoder::new();
	for chunk in pcm.chunks(chunk) {
		encoder.push(chunk, &mut frames);
	}
	encoder.finish(&mut frames);
	frames.into_bytes().to_vec()
}

fn encode(pcm: &[i16]) -> Vec<u8> {
	encode_in_chunks(pcm, 320)
}

fn access_units(adts: &[u8]) -> Vec<&[u8]> {
	let mut units = Vec::new();
	let mut rest = adts;
	while !rest.is_empty() {
		assert_eq!(rest[..3], [0xFF, 0xF1, 0x60]);
		let len = usize::from(rest[3] & 3) << 11
			| usize::from(rest[4]) << 3
			| usize::from(rest[5]) >> 5;
		let (unit, later) = rest.split_at(len);
		units.push(&unit[HEADER_BYTES..]);
		rest = later;
	}
	units
}

fn decode(adts: &[u8]) -> Vec<f32> {
	let mut params = AudioCodecParameters::new();
	params
		.for_codec(CODEC_ID_AAC)
		.with_sample_rate(SAMPLE_RATE as u32)
		.with_extra_data(Box::new(MONO_16_KHZ_AAC_LC));
	let mut decoder = symphonia::default::get_codecs()
		.make_audio_decoder(&params, &Default::default())
		.expect("an AAC decoder");
	let mut samples = Vec::new();
	for unit in access_units(adts) {
		let packet =
			Packet::new(0, Timestamp::ZERO, Duration::new(LONG as u64), unit);
		let decoded = decoder.decode(&packet).expect("a decodable frame");
		assert_eq!(decoded.spec().rate() as usize, SAMPLE_RATE);
		let mut frame = vec![0.0_f32; decoded.samples_interleaved()];
		decoded.copy_to_slice_interleaved(&mut frame);
		samples.extend(frame.iter().map(|sample| sample * 32_768.0));
	}
	samples
}

fn snr_db(original: &[i16], decoded: &[f32]) -> f64 {
	let heard = &decoded[PRIMING..PRIMING + original.len()];
	let mut signal = 0.0_f64;
	let mut noise = 0.0_f64;
	for (&wanted, &heard) in original.iter().zip(heard) {
		signal += f64::from(wanted).powi(2);
		noise += (f64::from(wanted) - f64::from(heard)).powi(2);
	}
	10.0 * (signal / noise).log10()
}

fn signal(seconds: f64, at: impl Fn(f64) -> f64) -> Vec<i16> {
	(0..(seconds * SAMPLE_RATE as f64) as usize)
		.map(|n| at(n as f64 / SAMPLE_RATE as f64) as i16)
		.collect()
}

fn tone(seconds: f64) -> Vec<i16> {
	signal(seconds, |t| 12_000.0 * (TAU * 440.0 * t).sin())
}

fn chirp(seconds: f64) -> Vec<i16> {
	let rate = (6_000.0 - 100.0) / seconds;
	signal(seconds, |t| {
		10_000.0 * (TAU * (100.0 * t + rate * t * t / 2.0)).sin()
	})
}

fn vowel(t: f64, pitch: f64, formants: [f64; 3]) -> f64 {
	(1..40)
		.map(|harmonic| {
			let frequency = pitch * f64::from(harmonic);
			let gain: f64 = formants
				.iter()
				.map(|formant| {
					1.0 / (1.0 + ((frequency - formant) / 120.0).powi(2))
				})
				.sum();
			gain * (TAU * frequency * t).sin()
		})
		.sum()
}

fn speech(seconds: f64) -> Vec<i16> {
	let vowels = [
		[730.0, 1090.0, 2440.0],
		[270.0, 2290.0, 3010.0],
		[300.0, 870.0, 2240.0],
	];
	let mut noise = 1_u32;
	signal(seconds, |t| {
		let syllable = (t / 0.22) as usize;
		let within = t / 0.22 - syllable as f64;
		let loudness = (within * std::f64::consts::PI).sin();
		let pitch = 110.0 + 12.0 * (syllable % 4) as f64;
		2_500.0 * loudness * vowel(t, pitch, vowels[syllable % vowels.len()])
	})
	.into_iter()
	.map(|sample| {
		noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
		sample.saturating_add((noise >> 24) as i16 - 128)
	})
	.collect()
}

fn white_noise(samples: usize, amplitude: f64) -> Vec<i16> {
	let mut state = 7_u32;
	(0..samples)
		.map(|_| {
			state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
			(f64::from(state as i32) / f64::from(i32::MAX) * amplitude) as i16
		})
		.collect()
}

fn square_wave(samples: usize) -> Vec<i16> {
	(0..samples)
		.map(|n| if n / 37 % 2 == 0 { i16::MAX } else { i16::MIN })
		.collect()
}

#[test]
fn a_pure_tone_survives_the_round_trip() {
	let pcm = tone(2.0);
	let snr = snr_db(&pcm, &decode(&encode(&pcm)));
	assert!(snr > 48.0, "{snr}");
}

#[test]
fn speech_survives_the_round_trip() {
	let pcm = speech(5.0);
	let snr = snr_db(&pcm, &decode(&encode(&pcm)));
	assert!(snr > 26.0, "{snr}");
}

#[test]
fn a_chirp_survives_the_round_trip() {
	let pcm = chirp(3.0);
	let snr = snr_db(&pcm, &decode(&encode(&pcm)));
	assert!(snr > 35.0, "{snr}");
}

#[test]
fn an_impulse_stays_where_it_was_without_smearing_ahead_of_itself() {
	for position in [4_000_usize, 4_500, 5_003, 5_555] {
		let mut pcm = vec![0_i16; 10_000];
		pcm[position] = 30_000;
		let decoded = decode(&encode(&pcm));
		let heard = &decoded[PRIMING..];
		let (loudest, peak) = heard
			.iter()
			.enumerate()
			.max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
			.expect("samples");
		assert_eq!(loudest, position);
		assert!(*peak > 20_000.0, "{peak}");

		let energy = |samples: &[f32]| -> f64 {
			samples.iter().map(|x| f64::from(*x).powi(2)).sum()
		};
		let early = energy(&heard[..position - 256]);
		assert!(early < energy(heard) * 1e-6, "{early}");
	}
}

#[test]
fn an_adts_reader_recognizes_the_recording() {
	let pcm = tone(1.0);
	let adts = encode(&pcm);
	let stream = MediaSourceStream::new(
		Box::new(Cursor::new(adts.clone())),
		Default::default(),
	);
	let mut reader = symphonia::default::get_probe()
		.probe(&Hint::new(), stream, Default::default(), Default::default())
		.expect("an ADTS stream");
	let params = reader
		.default_track(TrackType::Audio)
		.and_then(|track| track.codec_params.as_ref())
		.and_then(|params| params.audio())
		.expect("audio parameters");
	assert_eq!(params.codec, CODEC_ID_AAC);
	assert_eq!(params.sample_rate, Some(SAMPLE_RATE as u32));
	assert_eq!(params.channels.as_ref().map(|it| it.count()), Some(1));

	for unit in access_units(&adts) {
		let packet = reader.next_packet().expect("a readable packet");
		assert_eq!(&*packet.expect("a packet").data, unit);
	}
	assert!(reader.next_packet().expect("the end").is_none());
}

#[test]
fn the_bytes_do_not_depend_on_how_the_samples_are_chunked() {
	let pcm = speech(1.3);
	let whole = encode_in_chunks(&pcm, pcm.len());
	for chunk in [1, 160, 320, 1024, 4800] {
		assert_eq!(encode_in_chunks(&pcm, chunk), whole, "chunk of {chunk}");
	}
}

#[test]
fn every_recording_gets_one_frame_per_1024_samples_plus_one() {
	for samples in [0, 1, 1023, 1024, 1025, 3072, 5000] {
		let pcm = white_noise(samples, 9_000.0);
		let adts = encode(&pcm);
		let expected = samples.div_ceil(1024) + 1;
		assert_eq!(access_units(&adts).len(), expected, "{samples} samples");
		assert_eq!(decode(&adts).len(), expected * 1024);
	}
}

#[test]
fn nothing_follows_the_end_of_the_recording() {
	let pcm = white_noise(9_300, 9_000.0);
	let decoded = decode(&encode(&pcm));
	let loudness = |samples: &[f32]| {
		let energy: f32 = samples.iter().map(|x| x * x).sum();
		(energy / samples.len() as f32).sqrt()
	};
	let end = PRIMING + pcm.len();

	assert!(decoded.len() > end + 900);
	assert!(loudness(&decoded[end - 500..end]) > 4_000.0);
	assert!(loudness(&decoded[end + 600..]) < 400.0);
}

#[test]
fn a_quiet_start_is_given_all_the_bits_it_can_use() {
	let pcm = white_noise(6_000, 300.0);
	let snr = snr_db(&pcm, &decode(&encode(&pcm)));
	assert!(snr > 7.0, "{snr}");
}

#[test]
fn speech_is_held_at_32_kilobits_per_second() {
	let pcm = speech(5.0);
	let adts = encode(&pcm);
	let seconds = access_units(&adts).len() as f64 * 1024.0 / 16_000.0;
	let audio: usize =
		access_units(&adts).iter().map(|unit| unit.len() * 8).sum();

	let rate = audio as f64 / seconds;
	assert!((30_400.0..=33_600.0).contains(&rate), "{rate}");
	let with_headers = adts.len() as f64 * 8.0 / seconds;
	assert!((30_400.0..=33_600.0).contains(&with_headers));
}

#[test]
fn silence_is_padded_to_the_same_rate_and_decodes_as_silence() {
	let adts = encode(&vec![0; 5 * SAMPLE_RATE]);
	let sizes: Vec<usize> =
		access_units(&adts).iter().map(|unit| unit.len()).collect();

	assert!(sizes[2..].iter().all(|&size| size == FRAME_BITS / 8));
	assert!(decode(&adts).iter().all(|&sample| sample == 0.0));
}

#[test]
fn no_input_makes_a_frame_larger_than_a_decoder_must_accept() {
	let mut bursts = vec![0_i16; 30_000];
	for (n, sample) in bursts.iter_mut().enumerate() {
		if n % 1_700 < 40 {
			*sample = if n % 2 == 0 { i16::MAX } else { i16::MIN };
		}
	}
	let inputs = [
		Vec::new(),
		vec![i16::MIN],
		vec![i16::MAX; 20_000],
		vec![i16::MIN; 20_000],
		square_wave(30_000),
		white_noise(30_000, f64::from(i16::MAX)),
		bursts,
	];
	for pcm in inputs {
		let adts = encode(&pcm);
		let mut spent = 0;
		for (frame, unit) in access_units(&adts).iter().enumerate() {
			let bits = unit.len() * 8;
			spent += bits;
			assert!(bits <= FRAME_BITS + RESERVOIR_BITS);
			assert!(spent <= (frame + 1) * FRAME_BITS + RESERVOIR_BITS / 2);
		}
		decode(&adts);
	}
}

#[test]
fn short_windows_are_used_around_attacks_and_still_decode() {
	let mut pcm = speech(2.0);
	for n in (3_000..pcm.len()).step_by(5_300) {
		for sample in &mut pcm[n..n + 60] {
			*sample = sample.wrapping_mul(97).saturating_add(9_000);
		}
	}
	let mut encoder = AacEncoder::new();
	let mut frames = AdtsFrames::new();
	let mut seen = [false; 4];
	for chunk in pcm.chunks(128) {
		encoder.push(chunk, &mut frames);
		seen[encoder.state.previous as usize] = true;
	}
	encoder.finish(&mut frames);

	assert_eq!(seen, [true; 4]);
	assert!(snr_db(&pcm, &decode(&frames.into_bytes())) > 10.0);
}

#[test]
fn wiping_the_encoder_leaves_nothing_of_the_recording() {
	fn wiped_on_drop<T: ZeroizeOnDrop>(_: &T) {}

	let mut encoder = AacEncoder::new();
	let mut frames = AdtsFrames::new();
	let mut pcm = speech(2.0);
	pcm[20_000] = i16::MAX;
	encoder.push(&pcm, &mut frames);
	let state = &mut *encoder.state;
	wiped_on_drop(state);
	assert!(state.input != State::EMPTY.input);
	assert!(state.detector != State::EMPTY.detector);
	assert!(state.transform != State::EMPTY.transform);
	assert!(state.spectrum != State::EMPTY.spectrum);
	assert!(state.layout != State::EMPTY.layout);
	assert!(state.masking != State::EMPTY.masking);
	assert!(state.prepared != State::EMPTY.prepared);
	assert!(state.allocation != State::EMPTY.allocation);
	assert!(state.stream != State::EMPTY.stream);
	assert!(state.writer != State::EMPTY.writer);

	state.previous = WindowSequence::LongStop;
	state.short_next = true;
	state.reservoir = 1;
	state.zeroize();

	assert!(*state == State::EMPTY);
}

#[test]
fn fill_elements_use_up_the_room_they_are_given() {
	for bits in 0..8 * MAX_FRAME_BYTES {
		let mut writer = BitWriter::EMPTY;
		write_fill(bits, &mut writer);
		let left = bits - writer.bit_len();
		assert!(left < FILL_HEADER_BITS, "{left} of {bits}");
	}
}

fn read_bits(bytes: &[u8], position: &mut usize, count: usize) -> usize {
	(0..count).fold(0, |value, _| {
		let bit = (bytes[*position / 8] >> (7 - *position % 8)) & 1;
		*position += 1;
		(value << 1) | usize::from(bit)
	})
}

#[test]
fn fill_elements_hold_the_zeros_they_announce_and_nothing_else() {
	for bits in 0..4 * MAX_FRAME_BYTES {
		let mut writer = BitWriter::EMPTY;
		write_fill(bits, &mut writer);
		let end = writer.bit_len();
		writer.byte_align();
		let mut position = 0;
		while position < end {
			let mut read =
				|count| read_bits(writer.bytes(), &mut position, count);
			assert_eq!(read(3), 6);
			let count = match read(4) {
				15 => 14 + read(8),
				count => count,
			};
			assert!((0..count).all(|_| read(8) == 0), "{bits} bits");
		}
		assert_eq!(position, end);
	}
}

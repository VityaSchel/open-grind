use std::ffi::CStr;
use std::io::{BufReader, ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use pulseaudio::protocol::{
	read_command_message, write_command_message, write_descriptor,
	write_reply_message, AuthReply, ChannelMap, ChannelVolume, Command,
	CommandReply, CreateRecordStreamReply, Descriptor, DescriptorFlags,
	GetSourceInfo, PulseError, RecordStreamParams, SampleFormat, SampleSpec,
	SetClientNameReply, SourceInfo, SourceOutputInfo, MAX_VERSION,
};

pub const MICROPHONE: &CStr = c"alsa_input.pci.analog-stereo";
pub const MICROPHONE_INDEX: u32 = 5;
pub const FILTER_INDEX: u32 = 6;
pub const STREAM_INDEX: u32 = 40;

const CONTROL_CHANNEL: u32 = u32::MAX;

pub struct TempDir(PathBuf);

impl TempDir {
	pub fn new(name: &str) -> Self {
		let dir = std::env::temp_dir()
			.join(format!("og-voice-{}-{name}", std::process::id()));
		let _ = std::fs::remove_dir_all(&dir);
		std::fs::create_dir_all(&dir).expect("temporary directory");
		Self(dir)
	}

	pub fn path(&self) -> &Path {
		&self.0
	}
}

impl Drop for TempDir {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.0);
	}
}

pub fn microphone() -> SourceInfo {
	SourceInfo {
		index: MICROPHONE_INDEX,
		name: MICROPHONE.to_owned(),
		sample_spec: SampleSpec {
			format: SampleFormat::S32Le,
			channels: 2,
			sample_rate: 48_000,
		},
		channel_map: ChannelMap::stereo(),
		cvolume: ChannelVolume::norm(2),
		..Default::default()
	}
}

pub fn filter() -> SourceInfo {
	SourceInfo {
		index: FILTER_INDEX,
		name: c"effect_output.denoise".to_owned(),
		..microphone()
	}
}

pub fn audible_stream() -> SourceOutputInfo {
	SourceOutputInfo {
		index: STREAM_INDEX,
		source_index: MICROPHONE_INDEX,
		cvolume: ChannelVolume::norm(1),
		has_volume: true,
		..Default::default()
	}
}

pub struct FakeServer {
	socket: BufReader<UnixStream>,
	version: u16,
	pub cookie: Vec<u8>,
}

impl FakeServer {
	pub fn new(socket: UnixStream) -> Self {
		socket
			.set_read_timeout(Some(Duration::from_secs(10)))
			.expect("read timeout");
		Self {
			socket: BufReader::new(socket),
			version: MAX_VERSION,
			cookie: Vec::new(),
		}
	}

	pub fn greet(&mut self) {
		self.greet_as(MAX_VERSION);
	}

	pub fn greet_as(&mut self, newest: u16) {
		self.authenticate_as(newest);
		let (tag, command) = self.next();
		assert!(matches!(command, Command::SetClientName(_)));
		self.reply(tag, &SetClientNameReply { client_id: 3 });
	}

	pub fn authenticate_as(&mut self, newest: u16) {
		let (tag, Command::Auth(auth)) = self.next() else {
			panic!("the first command has to be the authentication");
		};
		assert!(!auth.supports_shm && !auth.supports_memfd);
		self.cookie = auth.cookie;
		self.version = newest.min(auth.version);
		self.reply(
			tag,
			&AuthReply {
				version: newest,
				..Default::default()
			},
		);
	}

	pub fn describe_source(&mut self, source: &SourceInfo) {
		let tag = self.expect_source_request();
		self.reply(tag, source);
	}

	pub fn describe_source_at(&mut self, index: u32, source: &SourceInfo) {
		let tag = self.expect_source_request_at(index);
		self.reply(tag, source);
	}

	pub fn refuse_source_at(&mut self, index: u32, error: PulseError) {
		let tag = self.expect_source_request_at(index);
		self.error(tag, error);
	}

	pub fn describe_stream(&mut self, stream: &SourceOutputInfo) {
		assert!(self.try_describe_stream(stream), "stream request");
	}

	pub fn try_describe_stream(&mut self, stream: &SourceOutputInfo) -> bool {
		let Ok((tag, command)) =
			read_command_message(&mut self.socket, self.version)
		else {
			return false;
		};
		assert_eq!(command, Command::GetSourceOutputInfo(STREAM_INDEX));
		self.reply(tag, stream);
		true
	}

	pub fn refuse_stream(&mut self, error: PulseError) {
		let (tag, command) = self.next();
		assert_eq!(command, Command::GetSourceOutputInfo(STREAM_INDEX));
		self.error(tag, error);
	}

	pub fn refuse_source(&mut self, error: PulseError) {
		let tag = self.expect_source_request();
		self.error(tag, error);
	}

	pub fn expect_stream(&mut self) -> (u32, RecordStreamParams) {
		let (tag, Command::CreateRecordStream(stream)) = self.next() else {
			panic!("a record stream should be requested");
		};
		(tag, stream)
	}

	pub fn create_stream(
		&mut self,
		tag: u32,
		channel: u32,
		source: &SourceInfo,
		suspended: bool,
	) {
		self.reply(
			tag,
			&CreateRecordStreamReply {
				channel,
				stream_index: STREAM_INDEX,
				sink_index: source.index,
				sink_name: Some(source.name.clone()),
				suspended,
				..Default::default()
			},
		);
	}

	pub fn attach_stream(&mut self, channel: u32) -> RecordStreamParams {
		let (tag, params) = self.expect_stream();
		self.create_stream(tag, channel, &microphone(), false);
		params
	}

	pub fn start_stream(&mut self, channel: u32) {
		self.greet();
		self.describe_source(&microphone());
		self.attach_stream(channel);
		self.describe_stream(&audible_stream());
	}

	pub fn start_filtered_stream(&mut self, channel: u32) {
		self.greet();
		self.describe_source(&microphone());
		let (tag, _) = self.expect_stream();
		self.create_stream(tag, channel, &filter(), false);
		self.describe_source_at(FILTER_INDEX, &filter());
		self.describe_stream(&audible_stream());
	}

	pub fn audio(&mut self, channel: u32, pcm: &[i16]) {
		assert!(self.try_audio(channel, pcm), "audio");
	}

	pub fn try_audio(&mut self, channel: u32, pcm: &[i16]) -> bool {
		let bytes: Vec<u8> =
			pcm.iter().flat_map(|sample| sample.to_le_bytes()).collect();
		self.try_frame(channel, &bytes)
	}

	pub fn frame(&mut self, channel: u32, bytes: &[u8]) {
		assert!(self.try_frame(channel, bytes), "frame");
	}

	fn try_frame(&mut self, channel: u32, bytes: &[u8]) -> bool {
		let mut frame = header(channel, bytes.len() as u32);
		frame.extend_from_slice(bytes);
		self.socket.get_mut().write_all(&frame).is_ok()
	}

	pub fn event(&mut self, command: &Command) {
		assert!(self.try_event(command), "event");
	}

	pub fn try_event(&mut self, command: &Command) -> bool {
		write_command_message(
			self.socket.get_mut(),
			u32::MAX,
			command,
			self.version,
		)
		.is_ok()
	}

	pub fn error(&mut self, tag: u32, error: PulseError) {
		write_command_message(
			self.socket.get_mut(),
			tag,
			&Command::Error(error),
			self.version,
		)
		.expect("error");
	}

	pub fn oversized_command(&mut self) {
		self.socket
			.get_mut()
			.write_all(&header(CONTROL_CHANNEL, 1 << 20))
			.expect("header");
	}

	pub fn hang_up(&mut self) {
		self.socket
			.get_ref()
			.shutdown(Shutdown::Both)
			.expect("hang up");
	}

	pub fn unread_bytes(&mut self) -> usize {
		let mut rest = Vec::new();
		self.socket.read_to_end(&mut rest).expect("end of stream")
	}

	pub fn wait_until_abandoned(&mut self) {
		let mut rest = Vec::new();
		if let Err(error) = self.socket.read_to_end(&mut rest) {
			assert_eq!(error.kind(), ErrorKind::ConnectionReset);
		}
	}

	fn expect_source_request(&mut self) -> u32 {
		let (tag, Command::GetSourceInfo(request)) = self.next() else {
			panic!("the default source should be looked up");
		};
		assert_eq!(request.index, None);
		assert_eq!(request.name.as_deref(), Some(c"@DEFAULT_SOURCE@"));
		tag
	}

	fn expect_source_request_at(&mut self, index: u32) -> u32 {
		let (tag, Command::GetSourceInfo(request)) = self.next() else {
			panic!("the source of the stream should be looked up");
		};
		let expected = GetSourceInfo {
			index: Some(index),
			name: None,
		};
		assert_eq!(request, expected);
		tag
	}

	fn next(&mut self) -> (u32, Command) {
		read_command_message(&mut self.socket, self.version).expect("command")
	}

	fn reply<R: CommandReply>(&mut self, tag: u32, reply: &R) {
		write_reply_message(self.socket.get_mut(), tag, reply, self.version)
			.expect("reply");
	}
}

fn header(channel: u32, length: u32) -> Vec<u8> {
	let mut header = Vec::new();
	write_descriptor(
		&mut header,
		&Descriptor {
			length,
			channel,
			offset: 0,
			flags: DescriptorFlags::empty(),
		},
	)
	.expect("header");
	header
}

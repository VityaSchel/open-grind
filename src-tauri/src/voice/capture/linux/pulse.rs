use std::io::{self, Read, Write};
use std::mem;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::thread;
use std::time::{Duration, Instant};

use pulseaudio::protocol::port_info::PortAvailable;
use pulseaudio::protocol::stream::{BufferAttr, StreamFlags};
use pulseaudio::protocol::{
	encode_command_message, read_descriptor, AuthParams, AuthReply, ChannelMap,
	ChannelVolume, Command, CommandReply, CommandTag, CreateRecordStreamReply,
	Descriptor, DescriptorFlags, GetSourceInfo, Prop, Props, ProtocolError,
	PulseError, RecordStreamParams, SampleFormat, SampleSpec,
	SetClientNameReply, SourceInfo, SourceOutputInfo, TagStructReader, Volume,
	DEFAULT_SOURCE, DESCRIPTOR_SIZE,
};
use zeroize::{Zeroize, Zeroizing};

use super::Patience;
use crate::voice::capture::worker::Watch;
use crate::voice::capture::{CaptureFailure, OpenError, SAMPLE_RATE};

pub const COOKIE_LENGTH: usize = 256;

const NEWEST_VERSION: u16 = 33;
const OLDEST_VERSION: u16 = 22;
const CONTROL_CHANNEL: u32 = u32::MAX;
const UNSOLICITED: u32 = u32::MAX;
const COMMAND_CAPACITY: usize = 64 * 1024;
const BYTES_PER_SAMPLE: usize = size_of::<i16>();
const BYTES_PER_SECOND: u32 = SAMPLE_RATE * BYTES_PER_SAMPLE as u32;
const FRAGMENT_BYTES: u32 = BYTES_PER_SECOND / 50;
const BUFFERED_BYTES: u32 = BYTES_PER_SECOND;
const CHUNK_SAMPLES: usize = 2048;
const CHUNK_BYTES: usize = CHUNK_SAMPLES * BYTES_PER_SAMPLE;
const SETTLING_POLL: Duration = Duration::from_millis(20);

pub type Cookie = [u8; COOKIE_LENGTH];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
	Refused(PulseError),
	NoMicrophone,
	Muted,
	StreamGone,
	Suspended,
	TimedOut,
	Disconnected,
	Malformed(String),
}

impl From<io::Error> for Trouble {
	fn from(error: io::Error) -> Self {
		match error.kind() {
			io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => {
				Self::TimedOut
			}
			_ => Self::Disconnected,
		}
	}
}

impl From<ProtocolError> for Trouble {
	fn from(error: ProtocolError) -> Self {
		match error {
			ProtocolError::ServerError(error) => Self::Refused(error),
			error => Self::Malformed(error.to_string()),
		}
	}
}

impl From<Trouble> for OpenError {
	fn from(trouble: Trouble) -> Self {
		match trouble {
			Trouble::Refused(PulseError::NoEntity)
			| Trouble::NoMicrophone
			| Trouble::StreamGone => Self::NoMicrophone,
			Trouble::Refused(
				PulseError::AccessDenied | PulseError::AuthKey,
			) => Self::Blocked,
			Trouble::Refused(PulseError::Busy | PulseError::BadState)
			| Trouble::Suspended => Self::Busy,
			Trouble::Muted => Self::Muted,
			trouble => Self::Failed(explain(&trouble)),
		}
	}
}

impl From<Trouble> for CaptureFailure {
	fn from(trouble: Trouble) -> Self {
		match trouble {
			Trouble::Refused(PulseError::NoEntity)
			| Trouble::NoMicrophone
			| Trouble::StreamGone
			| Trouble::TimedOut => Self::DeviceLost,
			Trouble::Suspended => Self::Interrupted,
			Trouble::Muted => Self::Silenced,
			trouble => Self::Failed(explain(&trouble)),
		}
	}
}

fn explain(trouble: &Trouble) -> String {
	match trouble {
		Trouble::Refused(error) => {
			format!("the audio server reported: {error}")
		}
		Trouble::NoMicrophone => "there is no microphone".to_owned(),
		Trouble::Muted => "the microphone is muted".to_owned(),
		Trouble::StreamGone => "the audio server ended the stream".to_owned(),
		Trouble::Suspended => "the microphone was suspended".to_owned(),
		Trouble::TimedOut => "the audio server went silent".to_owned(),
		Trouble::Disconnected => {
			"the audio server closed the connection".to_owned()
		}
		Trouble::Malformed(message) => {
			format!("the audio server sent a malformed message: {message}")
		}
	}
}

pub struct Connection {
	socket: UnixStream,
	patience: Duration,
	version: u16,
	requests: u32,
	channel: Option<u32>,
	command: Zeroizing<Vec<u8>>,
}

impl Connection {
	pub fn establish(
		socket: UnixStream,
		cookie: &Cookie,
		patience: Duration,
	) -> Result<Self, Trouble> {
		let mut connection = Self {
			socket,
			patience,
			version: NEWEST_VERSION,
			requests: 0,
			channel: None,
			command: Zeroizing::new(vec![0; COMMAND_CAPACITY]),
		};
		connection.expect_answers_within(patience)?;
		let server: AuthReply =
			connection.request(&Command::Auth(AuthParams {
				version: NEWEST_VERSION,
				supports_shm: false,
				supports_memfd: false,
				cookie: cookie.to_vec(),
			}))?;
		if server.version < OLDEST_VERSION {
			return Err(Trouble::Malformed(format!(
				"unsupported protocol version {}",
				server.version
			)));
		}
		connection.version = NEWEST_VERSION.min(server.version);
		let _: SetClientNameReply =
			connection.request(&Command::SetClientName(client_properties()))?;
		Ok(connection)
	}

	pub fn microphone(&mut self) -> Result<SourceInfo, Trouble> {
		self.usable_source(GetSourceInfo {
			index: None,
			name: Some(DEFAULT_SOURCE.to_owned()),
		})
	}

	fn usable_source(
		&mut self,
		source: GetSourceInfo,
	) -> Result<SourceInfo, Trouble> {
		let source = self.request(&Command::GetSourceInfo(source))?;
		check_usable(&source)?;
		Ok(source)
	}

	pub fn record(
		mut self,
		microphone: SourceInfo,
		patience: Patience,
	) -> Result<Recording, Trouble> {
		let stream: CreateRecordStreamReply =
			self.request(&Command::CreateRecordStream(RecordStreamParams {
				sample_spec: SampleSpec {
					format: SampleFormat::S16Le,
					channels: 1,
					sample_rate: SAMPLE_RATE,
				},
				channel_map: ChannelMap::mono(),
				source_name: Some(microphone.name.clone()),
				buffer_attr: BufferAttr {
					max_length: BUFFERED_BYTES,
					fragment_size: FRAGMENT_BYTES,
					..Default::default()
				},
				flags: StreamFlags {
					no_move: true,
					fail_on_suspend: true,
					adjust_latency: true,
					start_muted: Some(false),
					relative_volume: true,
					..Default::default()
				},
				cvolume: Some(ChannelVolume::norm(1)),
				props: stream_properties(),
				..Default::default()
			}))?;
		self.channel = Some(stream.channel);
		if stream.suspended {
			return Err(Trouble::Suspended);
		}
		let mut subjects = vec![
			Subject::Source(stream.sink_index),
			Subject::Stream(stream.stream_index),
		];
		if stream.sink_name.as_ref() != Some(&microphone.name) {
			subjects.push(Subject::FilteredMicrophone(microphone.index));
			let filter = self.usable_source(at(stream.sink_index))?;
			self.wait_until_turned_up(filter, patience.settling)?;
		}
		self.wait_until_turned_up(microphone, patience.settling)?;
		self.wait_until_audible(stream.stream_index, patience.settling)?;
		Ok(Recording {
			connection: self,
			patience,
			channel: stream.channel,
			watched: subjects.into_iter().map(Watched::new).collect(),
			bytes: Zeroizing::new(vec![0; CHUNK_BYTES]),
			samples: Zeroizing::new(vec![0; CHUNK_SAMPLES]),
		})
	}

	fn wait_until_turned_up(
		&mut self,
		mut source: SourceInfo,
		settling: Duration,
	) -> Result<(), Trouble> {
		let created = Instant::now();
		while is_turned_down(&source.cvolume) {
			if created.elapsed() >= settling {
				return Err(Trouble::Muted);
			}
			thread::sleep(SETTLING_POLL);
			source = self.usable_source(at(source.index))?;
		}
		Ok(())
	}

	fn wait_until_audible(
		&mut self,
		stream: u32,
		settling: Duration,
	) -> Result<(), Trouble> {
		let created = Instant::now();
		loop {
			let info = self.request(&Command::GetSourceOutputInfo(stream));
			let unsettled = match info {
				Ok(info) if !is_silenced(&info) => return Ok(()),
				Ok(_) => Err(Trouble::Muted),
				Err(Trouble::Refused(PulseError::NoEntity)) => Ok(()),
				Err(trouble) => return Err(trouble),
			};
			if created.elapsed() >= settling {
				return unsettled;
			}
			thread::sleep(SETTLING_POLL);
		}
	}

	fn send(&mut self, command: &Command) -> Result<u32, Trouble> {
		let request = self.requests;
		self.requests += 1;
		let mut message = Vec::new();
		encode_command_message(&mut message, request, command, self.version)?;
		self.socket.write_all(&message)?;
		Ok(request)
	}

	fn request<T: CommandReply>(
		&mut self,
		command: &Command,
	) -> Result<T, Trouble> {
		let request = self.send(command)?;
		let asked = Instant::now();
		while asked.elapsed() < self.patience {
			let header = self.next_header()?;
			if self.channel == Some(header.channel) {
				self.discard(&header)?;
				continue;
			}
			if header.channel != CONTROL_CHANNEL {
				return Err(unexpected_channel(&header));
			}
			let (version, streaming) = (self.version, self.channel.is_some());
			let mut message = self.next_command(&header)?;
			let mut payload = message;
			let mut fields = TagStructReader::new(&mut payload, version);
			let tag: CommandTag = fields.read_enum()?;
			let answered = fields.read_u32()?;
			match tag {
				CommandTag::Error
					if answered == request || answered == UNSOLICITED =>
				{
					return Err(Trouble::Refused(fields.read_enum()?));
				}
				CommandTag::Reply if answered == request => {
					return Ok(fields.read()?);
				}
				_ if streaming => {
					heed(Command::read_tag_prefixed(&mut message, version)?.1)?;
				}
				_ => {}
			}
		}
		Err(Trouble::TimedOut)
	}

	fn discard(&mut self, header: &Descriptor) -> Result<(), Trouble> {
		let mut left = header.length as usize;
		while left > 0 {
			let length = left.min(COMMAND_CAPACITY);
			left -= length;
			let bytes = &mut self.command[..length];
			let read = self.socket.read_exact(bytes);
			bytes.zeroize();
			read?;
		}
		Ok(())
	}

	fn expect_answers_within(
		&mut self,
		patience: Duration,
	) -> Result<(), Trouble> {
		self.patience = patience;
		self.socket.set_read_timeout(Some(patience))?;
		self.socket.set_write_timeout(Some(patience))?;
		Ok(())
	}

	fn next_header(&mut self) -> Result<Descriptor, Trouble> {
		let mut header = [0; DESCRIPTOR_SIZE];
		self.socket.read_exact(&mut header)?;
		Ok(read_descriptor(&mut header.as_slice())?)
	}

	fn next_command(&mut self, header: &Descriptor) -> Result<&[u8], Trouble> {
		let length = header.length as usize;
		let payload = self.command.get_mut(..length).ok_or_else(|| {
			Trouble::Malformed(format!("a command of {length} bytes"))
		})?;
		self.socket.read_exact(payload)?;
		Ok(payload)
	}
}

impl Drop for Connection {
	fn drop(&mut self) {
		let _ = self.socket.shutdown(Shutdown::Both);
	}
}

#[derive(Clone, Copy)]
enum Subject {
	Source(u32),
	FilteredMicrophone(u32),
	Stream(u32),
}

impl Subject {
	fn question(self) -> Command {
		match self {
			Self::Source(index) | Self::FilteredMicrophone(index) => {
				Command::GetSourceInfo(at(index))
			}
			Self::Stream(index) => Command::GetSourceOutputInfo(index),
		}
	}
}

struct Watched {
	subject: Subject,
	request: Option<u32>,
	is_missing: bool,
}

impl Watched {
	fn new(subject: Subject) -> Self {
		Self {
			subject,
			request: None,
			is_missing: false,
		}
	}

	fn found(
		&mut self,
		mut description: TagStructReader<'_>,
	) -> Result<(), Trouble> {
		self.is_missing = false;
		let is_silent = match self.subject {
			Subject::Source(_) | Subject::FilteredMicrophone(_) => {
				let source = description.read()?;
				check_usable(&source)?;
				is_turned_down(&source.cvolume)
			}
			Subject::Stream(_) => is_silenced(&description.read()?),
		};
		if is_silent {
			return Err(Trouble::Muted);
		}
		Ok(())
	}

	fn not_found(&mut self) -> Result<(), Trouble> {
		let was_missing = mem::replace(&mut self.is_missing, true);
		match self.subject {
			Subject::FilteredMicrophone(_) if was_missing => {
				Err(Trouble::NoMicrophone)
			}
			Subject::FilteredMicrophone(_)
			| Subject::Source(_)
			| Subject::Stream(_) => Ok(()),
		}
	}
}

pub struct Recording {
	connection: Connection,
	patience: Patience,
	channel: u32,
	watched: Vec<Watched>,
	bytes: Zeroizing<Vec<u8>>,
	samples: Zeroizing<Vec<i16>>,
}

impl Recording {
	pub fn run(
		&mut self,
		mut keep_going: impl FnMut(&mut [i16]) -> bool,
	) -> Result<(), Trouble> {
		let silence = self.patience.silence;
		let mut watch = Watch::new(silence, self.patience.recheck);
		let mut heard_anything = false;
		loop {
			let header = self.connection.next_header()?;
			if header.channel == self.channel {
				if !self.deliver(&header, &mut keep_going)? {
					return Ok(());
				}
				if !heard_anything {
					heard_anything = true;
					self.connection.expect_answers_within(silence)?;
				}
				watch.heard();
			} else if header.channel == CONTROL_CHANNEL {
				self.read_command(&header)?;
				if watch.has_fallen_silent() {
					return Err(Trouble::TimedOut);
				}
			} else {
				return Err(unexpected_channel(&header));
			}
			if watch.recheck_is_due() {
				self.ask_what_changed()?;
			}
		}
	}

	fn ask_what_changed(&mut self) -> Result<(), Trouble> {
		for watched in &mut self.watched {
			if watched.request.is_none() {
				let question = watched.subject.question();
				watched.request = Some(self.connection.send(&question)?);
			}
		}
		Ok(())
	}

	fn deliver(
		&mut self,
		header: &Descriptor,
		keep_going: &mut impl FnMut(&mut [i16]) -> bool,
	) -> Result<bool, Trouble> {
		let mut left = header.length as usize;
		if !left.is_multiple_of(BYTES_PER_SAMPLE)
			|| header.flags.intersects(DescriptorFlags::all())
		{
			return Err(Trouble::Malformed("not plain audio".to_owned()));
		}
		while left > 0 {
			let length = left.min(CHUNK_BYTES);
			left -= length;
			let bytes = &mut self.bytes[..length];
			self.connection.socket.read_exact(bytes)?;
			let samples = &mut self.samples[..length / BYTES_PER_SAMPLE];
			for (sample, bytes) in
				samples.iter_mut().zip(bytes.chunks_exact(BYTES_PER_SAMPLE))
			{
				*sample = i16::from_le_bytes([bytes[0], bytes[1]]);
			}
			bytes.zeroize();
			if !keep_going(samples) {
				return Ok(false);
			}
		}
		Ok(true)
	}

	fn read_command(&mut self, header: &Descriptor) -> Result<(), Trouble> {
		let version = self.connection.version;
		let mut payload = self.connection.next_command(header)?;
		let (answered, command) =
			Command::read_tag_prefixed(&mut payload, version)?;
		let asked_about = self
			.watched
			.iter_mut()
			.find(|watched| watched.request == Some(answered));
		let Some(watched) = asked_about else {
			return heed(command);
		};
		watched.request = None;
		match command {
			Command::Reply => {
				watched.found(TagStructReader::new(&mut payload, version))
			}
			Command::Error(PulseError::NoEntity) => watched.not_found(),
			command => heed(command),
		}
	}
}

fn heed(command: Command) -> Result<(), Trouble> {
	match command {
		Command::Error(error) => Err(Trouble::Refused(error)),
		Command::RecordStreamKilled(_) | Command::RecordStreamMoved(_) => {
			Err(Trouble::StreamGone)
		}
		Command::RecordStreamSuspended(stream) if stream.suspended => {
			Err(Trouble::Suspended)
		}
		_ => Ok(()),
	}
}

fn check_usable(source: &SourceInfo) -> Result<(), Trouble> {
	let unplugged = source
		.ports
		.get(source.active_port)
		.is_some_and(|port| port.available == PortAvailable::No);
	if source.monitor_of_sink_index.is_some() || unplugged {
		return Err(Trouble::NoMicrophone);
	}
	if source.muted {
		return Err(Trouble::Muted);
	}
	Ok(())
}

fn is_silenced(stream: &SourceOutputInfo) -> bool {
	let turned_down = stream.has_volume && is_turned_down(&stream.cvolume);
	stream.muted || turned_down
}

fn is_turned_down(volume: &ChannelVolume) -> bool {
	let mut channels = volume.channels().iter();
	channels.all(|volume| *volume == Volume::MUTED)
}

fn at(index: u32) -> GetSourceInfo {
	GetSourceInfo {
		index: Some(index),
		name: None,
	}
}

fn unexpected_channel(header: &Descriptor) -> Trouble {
	Trouble::Malformed(format!("data for channel {}", header.channel))
}

fn client_properties() -> Props {
	let mut properties = Props::new();
	properties.set(Prop::ApplicationName, c"Open Grind");
	properties.set(Prop::ApplicationId, c"org.opengrind");
	properties
}

fn stream_properties() -> Props {
	let mut properties = Props::new();
	properties.set(Prop::MediaName, c"Voice message");
	properties
}

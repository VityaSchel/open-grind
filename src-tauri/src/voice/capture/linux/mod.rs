mod pulse;
mod server;

#[cfg(test)]
mod fake_server;
#[cfg(test)]
mod tests;

use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use self::pulse::{Connection, Cookie};
use self::server::{Connector, Sockets};
use super::worker::CaptureThread;
use super::{
	Access, AccessRequest, Microphone, OpenError, OpenMicrophone, PcmSink,
};

#[derive(Clone, Copy)]
struct Patience {
	first_buffer: Duration,
	silence: Duration,
	settling: Duration,
	recheck: Duration,
}

impl Default for Patience {
	fn default() -> Self {
		Self {
			first_buffer: Duration::from_secs(3),
			silence: Duration::from_secs(2),
			settling: Duration::from_millis(500),
			recheck: Duration::from_millis(500),
		}
	}
}

pub struct LinuxMicrophone {
	server: Arc<Connector>,
	patience: Patience,
}

impl Default for LinuxMicrophone {
	fn default() -> Self {
		Self::new()
	}
}

impl LinuxMicrophone {
	pub fn new() -> Self {
		Self::with(Arc::new(server::sockets), Patience::default())
	}

	fn with(sockets: Sockets, patience: Patience) -> Self {
		Self {
			server: Arc::new(Connector::new(sockets)),
			patience,
		}
	}
}

impl Microphone for LinuxMicrophone {
	fn request_access(&self) -> AccessRequest<'_> {
		Box::pin(async {
			let server = self.server.clone();
			let patience = self.patience.first_buffer;
			tokio::task::spawn_blocking(move || check_access(&server, patience))
				.await
				.unwrap_or_else(|error| {
					Err(OpenError::Failed(error.to_string()))
				})
		})
	}

	fn open(
		&self,
		sink: PcmSink,
	) -> Result<Box<dyn OpenMicrophone>, OpenError> {
		let Patience { first_buffer, .. } = self.patience;
		let opening = Instant::now();
		let socket = self.server.connect(first_buffer, || sink.wanted())?;
		let patience = Patience {
			first_buffer: first_buffer.saturating_sub(opening.elapsed()),
			..self.patience
		};
		let microphone = capture(socket, server::cookie(), patience, sink)?;
		Ok(Box::new(microphone))
	}
}

fn check_access(
	server: &Connector,
	patience: Duration,
) -> Result<Access, OpenError> {
	let socket = server.connect(patience, || true)?;
	let mut connection =
		Connection::establish(socket, &server::cookie(), patience)?;
	connection.microphone()?;
	Ok(Access::Granted)
}

fn capture(
	socket: UnixStream,
	cookie: Zeroizing<Cookie>,
	patience: Patience,
	sink: PcmSink,
) -> Result<CaptureThread, OpenError> {
	let abort = socket
		.try_clone()
		.map_err(|error| OpenError::Failed(error.to_string()))?;
	CaptureThread::start(
		patience.first_buffer,
		sink,
		move || {
			let _ = abort.shutdown(Shutdown::Both);
		},
		move |worker| {
			let mut connection =
				Connection::establish(socket, &cookie, patience.first_buffer)?;
			let microphone = connection.microphone()?;
			if !worker.wanted() {
				return Ok(());
			}
			let mut recording = connection.record(microphone, patience)?;
			recording.run(|pcm| worker.deliver(pcm))
		},
	)
}

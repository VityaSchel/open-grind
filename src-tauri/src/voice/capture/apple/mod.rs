mod feed;
#[cfg(target_os = "ios")]
mod ios;
#[cfg(test)]
mod ios_pins;
#[cfg(any(target_os = "ios", test))]
mod ios_rules;
#[cfg(target_os = "macos")]
mod macos;
mod queue;

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::autoreleasepool;
use objc2::runtime::Bool;
use tokio::sync::oneshot;

use feed::{lock, Feed};
#[cfg(target_os = "ios")]
use ios as system;
#[cfg(target_os = "macos")]
use macos as system;

use super::{Access, OpenError, OpenMicrophone};

pub use system::AppleMicrophone;

const OPEN_TIMEOUT: Duration = Duration::from_secs(3);
const RELEASE_TIMEOUT: Duration = Duration::from_secs(5);

struct Recording<Watch> {
	feed: Arc<Feed>,
	_watch: Watch,
}

impl<Watch> Drop for Recording<Watch> {
	fn drop(&mut self) {
		self.feed.close();
		if !self.feed.until_released(RELEASE_TIMEOUT) {
			tracing::warn!("[voice] the microphone did not stop in time");
		}
	}
}

impl<Watch: Send> OpenMicrophone for Recording<Watch> {
	fn close(self: Box<Self>) {
		drop(self);
	}
}

fn record<Device, Watch: Send + 'static>(
	feed: Arc<Feed>,
	watch: Watch,
	acquire: impl FnOnce(&Arc<Feed>) -> Result<Device, OpenError> + Send + 'static,
) -> Result<Box<dyn OpenMicrophone>, OpenError> {
	let deadline = Instant::now() + OPEN_TIMEOUT;
	let recording = Recording {
		feed: Arc::clone(&feed),
		_watch: watch,
	};
	if let Some(ownership) = feed.own() {
		let feed = Arc::clone(&feed);
		thread::Builder::new()
			.name("voice-microphone".into())
			.spawn(move || {
				autoreleasepool(|_| match acquire(&feed) {
					Ok(device) => {
						feed.until_stopped();
						drop(device);
					}
					Err(refusal) => feed.refuse(refusal),
				});
				drop(ownership);
			})
			.map_err(|error| OpenError::Failed(error.to_string()))?;
	}
	feed.until_heard(deadline)?;
	Ok(Box::new(recording))
}

fn prompt() -> (RcBlock<dyn Fn(Bool)>, oneshot::Receiver<bool>) {
	let (sender, answer) = oneshot::channel();
	let sender = Mutex::new(Some(sender));
	let completion = RcBlock::new(move |granted: Bool| {
		if let Some(sender) = lock(&sender).take() {
			let _ = sender.send(granted.as_bool());
		}
	});
	(completion, answer)
}

async fn answered(answer: oneshot::Receiver<bool>) -> Access {
	match answer.await {
		Ok(true) => Access::JustGranted,
		Ok(false) | Err(_) => Access::Blocked,
	}
}

#[cfg(test)]
mod tests;

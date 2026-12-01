use std::ptr::NonNull;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2_avf_audio::{
	AVAudioSession, AVAudioSessionCategory, AVAudioSessionCategoryOptions,
	AVAudioSessionCategoryPlayAndRecord, AVAudioSessionCategoryRecord,
	AVAudioSessionInterruptionNotification, AVAudioSessionInterruptionTypeKey,
	AVAudioSessionMediaServicesWereLostNotification,
	AVAudioSessionMediaServicesWereResetNotification,
	AVAudioSessionModeDefault, AVAudioSessionRouteChangeNotification,
	AVAudioSessionSetActiveOptions,
};
use objc2_foundation::{
	NSError, NSNotification, NSNotificationCenter, NSNotificationName,
	NSNumber, NSString,
};
use objc2_ui_kit::{
	UIAccessibilityIsVoiceOverRunning, UIApplication,
	UIApplicationDidEnterBackgroundNotification, UIApplicationState,
};
use tauri::{AppHandle, Runtime};
use tokio::sync::oneshot;

use super::feed::{lock, Feed};
use super::ios_rules::{
	input_changed, interruption_began, standing, Wakefulness,
};
use super::queue::{refusal, Queue, Status};
use super::{answered, prompt, record};
use crate::uikit::on_main_thread;
use crate::voice::capture::{
	Access, AccessRequest, CaptureFailure, Microphone, OpenError,
	OpenMicrophone, PcmSink,
};

pub use super::ios_rules::{refusal_of, stopped_by_itself};

const STATE_TIMEOUT: Duration = Duration::from_secs(1);
const HIDE_TIMEOUT: Duration = Duration::from_secs(2);

static WAKEFULNESS: Mutex<Wakefulness> = Mutex::new(Wakefulness::new());

pub struct AppleMicrophone<R: Runtime> {
	app: AppHandle<R>,
}

impl<R: Runtime> AppleMicrophone<R> {
	pub fn new(app: AppHandle<R>) -> Self {
		Self { app }
	}

	fn screen(&self) -> Result<Screen, OpenError> {
		let (tell, told) = mpsc::sync_channel(1);
		on_main_thread(&self.app, "voice", move |mtm| {
			let state =
				UIApplication::sharedApplication(mtm).applicationState();
			let _ = tell.send(Screen {
				hidden: state == UIApplicationState::Background,
				spoken: UIAccessibilityIsVoiceOverRunning(),
			});
		});
		told.recv_timeout(STATE_TIMEOUT).map_err(|error| {
			OpenError::Failed(format!(
				"the main thread did not answer: {error}"
			))
		})
	}
}

impl<R: Runtime> Microphone for AppleMicrophone<R> {
	fn request_access(&self) -> AccessRequest<'_> {
		Box::pin(async {
			match current_access()? {
				Some(access) => Ok(access),
				None => Ok(answered(ask()).await),
			}
		})
	}

	fn open(
		&self,
		sink: PcmSink,
	) -> Result<Box<dyn OpenMicrophone>, OpenError> {
		let feed = Feed::new(sink);
		let awake = AwakeScreen::keep(&self.app);
		let background = watch_for_background(&feed);
		let screen = self.screen()?;
		if screen.hidden {
			feed.fail(CaptureFailure::Hidden);
		}
		record(feed, (background, awake), move |feed| {
			if current_access()? != Some(Access::Granted) {
				return Err(OpenError::Blocked);
			}
			feed.still_wanted()?;
			let session = ActiveSession::begin(screen)?;
			let watchers = session.watch(feed)?;
			feed.still_wanted()?;
			let queue = Queue::new(feed)?;
			queue.start()?;
			Ok((watchers, queue, session))
		})
	}
}

#[derive(Clone, Copy)]
struct Screen {
	hidden: bool,
	spoken: bool,
}

struct AwakeScreen<R: Runtime>(AppHandle<R>);

impl<R: Runtime> AwakeScreen<R> {
	fn keep(app: &AppHandle<R>) -> Self {
		on_main_thread(app, "voice", |mtm| {
			let application = UIApplication::sharedApplication(mtm);
			lock(&WAKEFULNESS).hold(application.isIdleTimerDisabled());
			application.setIdleTimerDisabled(true);
		});
		Self(app.clone())
	}
}

impl<R: Runtime> Drop for AwakeScreen<R> {
	fn drop(&mut self) {
		on_main_thread(&self.0, "voice", |mtm| {
			let before = lock(&WAKEFULNESS).release();
			if let Some(disabled) = before {
				UIApplication::sharedApplication(mtm)
					.setIdleTimerDisabled(disabled);
			}
		});
	}
}

fn shared_session() -> Retained<AVAudioSession> {
	unsafe { AVAudioSession::sharedInstance() }
}

#[allow(deprecated)]
fn current_access() -> Result<Option<Access>, OpenError> {
	let session = shared_session();
	if !unsafe { session.isInputAvailable() } {
		return Err(OpenError::NoMicrophone);
	}
	Ok(standing(unsafe { session.recordPermission() }.0))
}

#[allow(deprecated)]
fn ask() -> oneshot::Receiver<bool> {
	let (completion, answer) = prompt();
	unsafe { shared_session().requestRecordPermission(&completion) };
	answer
}

struct Purpose {
	category: Option<&'static AVAudioSessionCategory>,
	options: AVAudioSessionCategoryOptions,
}

fn purpose(screen: Screen) -> Purpose {
	if screen.spoken {
		Purpose {
			category: unsafe { AVAudioSessionCategoryPlayAndRecord },
			options: AVAudioSessionCategoryOptions::DefaultToSpeaker
				| AVAudioSessionCategoryOptions::AllowBluetoothA2DP,
		}
	} else {
		Purpose {
			category: unsafe { AVAudioSessionCategoryRecord },
			options: AVAudioSessionCategoryOptions::empty(),
		}
	}
}

struct ActiveSession {
	session: Retained<AVAudioSession>,
	category: Retained<NSString>,
	mode: Retained<NSString>,
	options: AVAudioSessionCategoryOptions,
}

impl ActiveSession {
	fn begin(screen: Screen) -> Result<Self, OpenError> {
		let session = shared_session();
		let active = unsafe {
			Self {
				category: session.category(),
				mode: session.mode(),
				options: session.categoryOptions(),
				session,
			}
		};
		active.activate(purpose(screen))?;
		Ok(active)
	}

	fn activate(&self, purpose: Purpose) -> Result<(), OpenError> {
		let (Some(category), Some(mode)) =
			(purpose.category, unsafe { AVAudioSessionModeDefault })
		else {
			return Err(OpenError::Failed(
				"AVAudioSession has no record category".into(),
			));
		};
		unsafe {
			self.session
				.setCategory_mode_options_error(category, mode, purpose.options)
				.map_err(|error| refused("setCategory", &error))?;
			self.session
				.setAllowHapticsAndSystemSoundsDuringRecording_error(true)
				.map_err(|error| refused("setAllowHaptics", &error))?;
			self.prefer_no_alerts(true);
			self.session
				.setActive_error(true)
				.map_err(|error| refused("setActive", &error))
		}
	}

	fn prefer_no_alerts(&self, preferred: bool) {
		tolerate("setPrefersNoInterruptions", unsafe {
			self.session
				.setPrefersNoInterruptionsFromSystemAlerts_error(preferred)
		});
	}

	fn watch(&self, feed: &Arc<Feed>) -> Result<Vec<Observer>, OpenError> {
		let input =
			current_input(&self.session).ok_or(OpenError::NoMicrophone)?;
		let watchers = [
			watch_for_interruption(feed),
			watch_for_route_change(feed, input.clone()),
			watch_for_media_services(feed, unsafe {
				AVAudioSessionMediaServicesWereLostNotification
			}),
			watch_for_media_services(feed, unsafe {
				AVAudioSessionMediaServicesWereResetNotification
			}),
		];
		if input_changed(&input, current_input(&self.session).as_deref()) {
			return Err(OpenError::NoMicrophone);
		}
		Ok(watchers.into_iter().flatten().collect())
	}
}

impl Drop for ActiveSession {
	fn drop(&mut self) {
		tolerate("setActive", unsafe {
			self.session.setActive_withOptions_error(
				false,
				AVAudioSessionSetActiveOptions::NotifyOthersOnDeactivation,
			)
		});
		self.prefer_no_alerts(false);
		tolerate("setAllowHaptics", unsafe {
			self.session
				.setAllowHapticsAndSystemSoundsDuringRecording_error(false)
		});
		tolerate("setCategory", unsafe {
			self.session.setCategory_mode_options_error(
				&self.category,
				&self.mode,
				self.options,
			)
		});
	}
}

fn refused(step: &str, error: &NSError) -> OpenError {
	match Status::try_from(error.code()) {
		Ok(status) => refusal(step, status),
		Err(_) => {
			OpenError::Failed(format!("{step} failed with {}", error.code()))
		}
	}
}

fn tolerate(step: &str, result: Result<(), Retained<NSError>>) {
	if let Err(error) = result {
		tracing::warn!("[voice] {step} failed with {}", error.code());
	}
}

fn current_input(session: &AVAudioSession) -> Option<String> {
	let inputs = unsafe { session.currentRoute().inputs() };
	inputs
		.firstObject()
		.map(|input| unsafe { input.UID() }.to_string())
}

fn watch_for_background(feed: &Arc<Feed>) -> Observer {
	let feed = Arc::clone(feed);
	observe(
		unsafe { UIApplicationDidEnterBackgroundNotification },
		move |_| {
			feed.fail(CaptureFailure::Hidden);
			if !feed.until_released(HIDE_TIMEOUT) {
				tracing::warn!("[voice] the microphone outlived the screen");
			}
		},
	)
}

fn watch_for_interruption(feed: &Arc<Feed>) -> Option<Observer> {
	let feed = Arc::clone(feed);
	let name = unsafe { AVAudioSessionInterruptionNotification }?;
	Some(observe(name, move |notification| {
		if interruption_began(interruption_kind(notification)) {
			feed.fail(CaptureFailure::Interrupted);
		}
	}))
}

fn interruption_kind(notification: &NSNotification) -> Option<usize> {
	let key: &AnyObject = unsafe { AVAudioSessionInterruptionTypeKey }?;
	notification
		.userInfo()?
		.objectForKey(key)?
		.downcast::<NSNumber>()
		.ok()
		.map(|kind| kind.as_usize())
}

fn watch_for_route_change(feed: &Arc<Feed>, input: String) -> Option<Observer> {
	let feed = Arc::clone(feed);
	let name = unsafe { AVAudioSessionRouteChangeNotification }?;
	Some(observe(name, move |_| {
		let current = current_input(&shared_session());
		if input_changed(&input, current.as_deref()) {
			feed.fail(CaptureFailure::DeviceLost);
		}
	}))
}

fn watch_for_media_services(
	feed: &Arc<Feed>,
	name: Option<&'static NSNotificationName>,
) -> Option<Observer> {
	let feed = Arc::clone(feed);
	Some(observe(name?, move |_| {
		feed.fail(CaptureFailure::Failed(
			"the audio services restarted".into(),
		));
	}))
}

struct Observer(Retained<ProtocolObject<dyn NSObjectProtocol>>);

unsafe impl Send for Observer {}

impl Drop for Observer {
	fn drop(&mut self) {
		unsafe {
			NSNotificationCenter::defaultCenter()
				.removeObserver(self.0.as_ref());
		}
	}
}

fn observe(
	name: &NSNotificationName,
	react: impl Fn(&NSNotification) + Send + Sync + 'static,
) -> Observer {
	let block = RcBlock::new(move |notification: NonNull<NSNotification>| {
		react(unsafe { notification.as_ref() });
	});
	Observer(unsafe {
		NSNotificationCenter::defaultCenter()
			.addObserverForName_object_queue_usingBlock(
				Some(name),
				None,
				None,
				&block,
			)
	})
}

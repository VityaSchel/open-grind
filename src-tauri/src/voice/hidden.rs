use tauri::{AppHandle, Manager, Runtime};

use super::{EndReason, VoiceRecorder};

fn end_recordings<R: Runtime>(app: &AppHandle<R>) {
	if let Some(voice) = app.try_state::<VoiceRecorder>() {
		voice.end_all(EndReason::Hidden);
	}
}

#[cfg(target_os = "android")]
pub(crate) fn watch(app: &AppHandle) {
	let app = app.clone();
	super::capture::android::on_hidden(move || end_recordings(&app));
}

#[cfg(target_os = "ios")]
pub(crate) fn watch(app: &AppHandle) {
	use std::cell::OnceCell;

	use objc2_ui_kit::UIApplicationDidEnterBackgroundNotification;

	use crate::uikit::{observe, on_main_thread, Observer};

	thread_local! {
		static OBSERVER: OnceCell<Observer> = const { OnceCell::new() };
	}

	let watched = app.clone();
	on_main_thread(app, "voice", move |_| {
		OBSERVER.with(|observer| {
			observer.get_or_init(|| unsafe {
				observe(
					UIApplicationDidEnterBackgroundNotification,
					move |_, _| end_recordings(&watched),
				)
			});
		});
	});
}

#[cfg(target_os = "macos")]
pub(crate) fn watch(app: &AppHandle) {
	use std::sync::OnceLock;

	use objc2::rc::Retained;

	static WATCH: OnceLock<Retained<macos::ScreenWatch>> = OnceLock::new();

	let app = app.clone();
	WATCH.get_or_init(|| macos::screen_watch(move || end_recordings(&app)));
}

#[cfg(target_os = "macos")]
mod macos {
	use objc2::rc::Retained;
	use objc2::runtime::{AnyObject, NSObject};
	use objc2::{
		class, define_class, msg_send, sel, AllocAnyThread, DefinedClass,
	};
	use objc2_app_kit::{
		NSWorkspace, NSWorkspaceScreensDidSleepNotification,
		NSWorkspaceSessionDidResignActiveNotification,
	};
	use objc2_foundation::{NSNotification, NSNotificationName, NSString};

	const SCREEN_IS_LOCKED: &str = "com.apple.screenIsLocked";
	const DELIVER_IMMEDIATELY: usize = 4;

	type Reaction = Box<dyn Fn() + Send + Sync>;

	define_class!(
		#[unsafe(super(NSObject))]
		#[name = "OpenGrindScreenWatch"]
		#[ivars = Reaction]
		pub struct ScreenWatch;

		impl ScreenWatch {
			#[unsafe(method(screenHidden:))]
			fn screen_hidden(&self, _notification: &NSNotification) {
				(self.ivars())();
			}
		}
	);

	impl ScreenWatch {
		fn new(reaction: Reaction) -> Retained<Self> {
			let this = Self::alloc().set_ivars(reaction);
			unsafe { msg_send![super(this), init] }
		}

		fn listen_to_workspace(&self, name: &NSNotificationName) {
			let center = NSWorkspace::sharedWorkspace().notificationCenter();
			unsafe {
				center.addObserver_selector_name_object(
					self,
					sel!(screenHidden:),
					Some(name),
					None,
				);
			}
		}

		fn listen_to_every_process(&self, center: &NSObject, name: &str) {
			let name = NSString::from_str(name);
			let any_sender: Option<&AnyObject> = None;
			unsafe {
				let _: () = msg_send![
					center,
					addObserver: self,
					selector: sel!(screenHidden:),
					name: &*name,
					object: any_sender,
					suspensionBehavior: DELIVER_IMMEDIATELY
				];
			}
		}
	}

	pub fn screen_watch(
		reaction: impl Fn() + Send + Sync + 'static,
	) -> Retained<ScreenWatch> {
		let every_process: Retained<NSObject> = unsafe {
			msg_send![class!(NSDistributedNotificationCenter), defaultCenter]
		};
		screen_watch_through(&every_process, reaction)
	}

	fn screen_watch_through(
		every_process: &NSObject,
		reaction: impl Fn() + Send + Sync + 'static,
	) -> Retained<ScreenWatch> {
		let watch = ScreenWatch::new(Box::new(reaction));
		unsafe {
			watch.listen_to_workspace(NSWorkspaceScreensDidSleepNotification);
			watch.listen_to_workspace(
				NSWorkspaceSessionDidResignActiveNotification,
			);
		}
		watch.listen_to_every_process(every_process, SCREEN_IS_LOCKED);
		watch
	}

	#[cfg(test)]
	mod tests {
		use std::sync::Mutex;

		use objc2::runtime::Sel;
		use tauri::test::{
			mock_builder, mock_context, noop_assets, MockRuntime,
		};
		use tauri::App;

		use super::*;
		use crate::voice::hidden::end_recordings;
		use crate::voice::test_support::Rig;
		use crate::voice::{EndReason, VoiceEvent};

		const A: &str = "attempt-a";

		fn post(name: &NSNotificationName) {
			let center = NSWorkspace::sharedWorkspace().notificationCenter();
			unsafe { center.postNotificationName_object(name, None) };
		}

		async fn watched() -> (Rig, Retained<ScreenWatch>, App<MockRuntime>) {
			let rig = Rig::new();
			let app = mock_builder()
				.manage(rig.recorder.clone())
				.build(mock_context(noop_assets()))
				.expect("mock app");
			rig.record(A).await;
			let handle = app.handle().clone();
			let watch = screen_watch(move || end_recordings(&handle));
			(rig, watch, app)
		}

		define_class!(
			#[unsafe(super(NSObject))]
			#[name = "OpenGrindFakeDistributedCenter"]
			#[ivars = Mutex<Vec<(String, usize)>>]
			struct FakeCenter;

			impl FakeCenter {
				#[unsafe(method(addObserver:selector:name:object:suspensionBehavior:))]
				fn add_observer(
					&self,
					observer: &AnyObject,
					selector: Sel,
					name: &NSString,
					_object: Option<&AnyObject>,
					behavior: usize,
				) {
					let answers: bool = unsafe {
						msg_send![observer, respondsToSelector: selector]
					};
					assert!(answers);
					let mut heard = self.ivars().lock().expect("heard");
					heard.push((name.to_string(), behavior));
				}
			}
		);

		#[test]
		fn a_locked_screen_is_heard_even_while_another_app_is_in_front() {
			let center: Retained<FakeCenter> = unsafe {
				msg_send![
					super(FakeCenter::alloc().set_ivars(Mutex::default())),
					init
				]
			};

			let _watch = screen_watch_through(&center, || {});

			assert_eq!(
				*center.ivars().lock().expect("heard"),
				[("com.apple.screenIsLocked".to_owned(), 4)]
			);
		}

		#[tokio::test(start_paused = true)]
		async fn a_sleeping_display_or_another_user_ends_the_recording() {
			for name in unsafe {
				[
					NSWorkspaceScreensDidSleepNotification,
					NSWorkspaceSessionDidResignActiveNotification,
				]
			} {
				let (rig, _watch, _app) = watched().await;
				assert!(rig.say());

				post(name);

				assert!(!rig.say());
				rig.settle().await;
				assert_eq!(
					rig.closing_words(),
					[VoiceEvent::Ended {
						reason: EndReason::Hidden
					}]
				);
			}
		}
	}
}

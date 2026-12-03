use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use jni::objects::{JByteBuffer, JObject};
use jni::sys::{jboolean, jint, jlong, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;
use serde::{Deserialize, Serialize};
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{AppHandle, Manager, Wry};

use super::android_capture::{access_of, Capture, CaptureEnd, Captures};
use super::{
	Access, AccessRequest, Microphone, OpenError, OpenMicrophone, PcmSink,
};
use crate::error::AppError;

const OPEN_PATIENCE: Duration = Duration::from_secs(3);
const RELEASE_PATIENCE: Duration = Duration::from_secs(2);

static CAPTURES: Captures = Captures::new();
static ON_HIDDEN: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

struct AndroidVoice {
	handle: PluginHandle<Wry>,
}

#[derive(Deserialize)]
struct AccessResponse {
	state: String,
}

#[derive(Serialize)]
struct StartRequest {
	session: i64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct GestureRect {
	pub x: f64,
	pub y: f64,
	pub width: f64,
	pub height: f64,
}

#[derive(Serialize)]
struct GestureExclusion {
	rect: Option<GestureRect>,
}

pub fn plugin() -> TauriPlugin<Wry> {
	Builder::new("voice")
		.setup(|app, api| {
			let handle = api.register_android_plugin(
				"org.opengrind.voice",
				"VoicePlugin",
			)?;
			app.manage(AndroidVoice { handle });
			Ok(())
		})
		.build()
}

pub fn on_hidden(act: impl Fn() + Send + Sync + 'static) {
	let _ = ON_HIDDEN.set(Box::new(act));
}

pub struct AndroidMicrophone {
	app: AppHandle,
}

impl AndroidMicrophone {
	pub fn new(app: AppHandle) -> Self {
		Self { app }
	}

	fn handle(&self) -> Option<PluginHandle<Wry>> {
		let voice = self.app.try_state::<AndroidVoice>()?;
		Some(voice.handle.clone())
	}
}

impl Microphone for AndroidMicrophone {
	fn request_access(&self) -> AccessRequest<'_> {
		Box::pin(async {
			let handle = self.handle().ok_or_else(no_plugin)?;
			let request_outlives_its_caller =
				tauri::async_runtime::spawn(access(handle));
			request_outlives_its_caller
				.await
				.unwrap_or_else(|error| Err(failed(&error)))
		})
	}

	fn open(
		&self,
		sink: PcmSink,
	) -> Result<Box<dyn OpenMicrophone>, OpenError> {
		let handle = self.handle().ok_or_else(no_plugin)?;
		let capture = CAPTURES.begin(sink);
		tauri::async_runtime::spawn(start(handle, capture.id()));
		let microphone = Box::new(AndroidOpenMicrophone(capture));
		match microphone.0.wait_for_audio(OPEN_PATIENCE) {
			Ok(()) => Ok(microphone),
			Err(error) => {
				microphone.close();
				Err(error)
			}
		}
	}
}

struct AndroidOpenMicrophone(Arc<Capture>);

impl OpenMicrophone for AndroidOpenMicrophone {
	fn close(self: Box<Self>) {
		CAPTURES.close(&self.0, RELEASE_PATIENCE);
	}
}

impl Drop for AndroidOpenMicrophone {
	fn drop(&mut self) {
		CAPTURES.close(&self.0, Duration::ZERO);
	}
}

async fn access(handle: PluginHandle<Wry>) -> Result<Access, OpenError> {
	let response: AccessResponse = handle
		.run_mobile_plugin_async("access", ())
		.await
		.map_err(|error| failed(&error))?;
	access_of(&response.state)
}

async fn start(handle: PluginHandle<Wry>, session: i64) {
	let started = handle
		.run_mobile_plugin_async::<serde_json::Value>(
			"start",
			StartRequest { session },
		)
		.await;
	if let Err(error) = started {
		tracing::warn!("[voice] could not start capturing: {error}");
		CAPTURES.released(session);
	}
}

fn failed(error: &impl ToString) -> OpenError {
	OpenError::Failed(error.to_string())
}

fn no_plugin() -> OpenError {
	OpenError::Failed("the voice plugin is not registered".to_owned())
}

pub async fn set_gesture_exclusion(
	app: &AppHandle,
	rect: Option<GestureRect>,
) -> Result<(), AppError> {
	let handle = app
		.try_state::<AndroidVoice>()
		.ok_or(AppError::NotInitialized)?
		.handle
		.clone();
	handle
		.run_mobile_plugin_async::<serde_json::Value>(
			"setGestureExclusion",
			GestureExclusion { rect },
		)
		.await
		.map_err(|error| {
			AppError::Http(format!(
				"Could not exclude the system gesture: {error}"
			))
		})?;
	Ok(())
}

#[tauri::command]
pub async fn voice_exclude_gesture(
	app: AppHandle,
	rect: Option<GestureRect>,
) -> Result<(), AppError> {
	set_gesture_exclusion(&app, rect).await
}

#[no_mangle]
pub extern "system" fn Java_org_opengrind_voice_VoiceNative_nativePcm<
	'local,
>(
	env: JNIEnv<'local>,
	_this: JObject<'local>,
	session: jlong,
	pcm: JByteBuffer<'local>,
	bytes: jint,
) -> jboolean {
	let wanted = guarded(session, || hand_over(&env, session, &pcm, bytes));
	if wanted.unwrap_or(false) {
		JNI_TRUE
	} else {
		JNI_FALSE
	}
}

#[no_mangle]
pub extern "system" fn Java_org_opengrind_voice_VoiceNative_nativeEnded<
	'local,
>(
	_env: JNIEnv<'local>,
	_this: JObject<'local>,
	session: jlong,
	reason: jint,
) {
	guarded(session, || {
		CAPTURES.end(session, CaptureEnd::from_code(reason))
	});
}

#[no_mangle]
pub extern "system" fn Java_org_opengrind_voice_VoiceNative_nativeReleased<
	'local,
>(
	_env: JNIEnv<'local>,
	_this: JObject<'local>,
	session: jlong,
) {
	guarded(session, || CAPTURES.released(session));
}

#[no_mangle]
pub extern "system" fn Java_org_opengrind_voice_VoiceNative_nativeHidden<
	'local,
>(
	_env: JNIEnv<'local>,
	_this: JObject<'local>,
) {
	let acted = catch_unwind(AssertUnwindSafe(|| {
		if let Some(act) = ON_HIDDEN.get() {
			act();
		}
	}));
	if acted.is_err() {
		tracing::error!("[voice] panicked while the app was being hidden");
	}
}

fn hand_over(
	env: &JNIEnv<'_>,
	session: i64,
	pcm: &JByteBuffer<'_>,
	bytes: i32,
) -> bool {
	let (Ok(address), Ok(capacity)) = (
		env.get_direct_buffer_address(pcm),
		env.get_direct_buffer_capacity(pcm),
	) else {
		CAPTURES.end(session, CaptureEnd::Failed);
		return false;
	};
	let buffer = unsafe { std::slice::from_raw_parts_mut(address, capacity) };
	CAPTURES.hand_over(session, buffer, bytes)
}

fn guarded<T>(session: i64, act: impl FnOnce() -> T) -> Option<T> {
	match catch_unwind(AssertUnwindSafe(act)) {
		Ok(done) => Some(done),
		Err(_) => {
			tracing::error!("[voice] panicked on the capture thread");
			let _ = catch_unwind(|| CAPTURES.end(session, CaptureEnd::Failed));
			None
		}
	}
}

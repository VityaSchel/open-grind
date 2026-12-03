use super::android_capture::{access_of, CaptureEnd};
use super::{Access, OpenError, SAMPLE_RATE};
use crate::pin_support::{
	braced_block, camel_case, kotlin_package, manifest_element, spaced_match,
	squashed, xml_attribute, MANIFEST,
};

const BRIDGE: &str = include_str!("android.rs");

const NATIVE: &str = include_str!(
	"../../../gen/android/app/src/main/java/org/opengrind/voice/VoiceNative.kt"
);

const CAPTURE: &str = include_str!(
	"../../../gen/android/app/src/main/java/org/opengrind/voice/VoiceCapture.kt"
);

const PLUGIN: &str = include_str!(
	"../../../gen/android/app/src/main/java/org/opengrind/voice/VoicePlugin.kt"
);

const SCREEN: &str = include_str!(
	"../../../gen/android/app/src/main/java/org/opengrind/voice/VoiceScreen.kt"
);

const WINDOW_WATCH: &str = include_str!(
	"../../../gen/android/app/src/main/java/org/opengrind/voice/WindowWatch.kt"
);

const MICROPHONE: &str = include_str!(
	"../../../gen/android/app/src/main/java/org/opengrind/voice/Microphone.kt"
);

const MEMORY: &str = include_str!(
	"../../../gen/android/app/src/main/java/org/opengrind/voice/RefusalMemory.kt"
);

const ACTIVITY: &str = include_str!(
	"../../../gen/android/app/src/main/java/org/opengrind/AppActivity.kt"
);

const END: &str = include_str!(
	"../../../android-logic/src/main/kotlin/org/opengrind/voice/CaptureEnd.kt"
);

const STATE: &str = include_str!(
	"../../../android-logic/src/main/kotlin/org/opengrind/voice/MicrophoneState.kt"
);

fn symbol(method: &str) -> String {
	format!(
		"Java_{}_VoiceNative_{method}",
		kotlin_package(NATIVE, "VoiceNative.kt").replace('.', "_")
	)
}

fn jni_type(kotlin: &str) -> &'static str {
	match kotlin {
		"Long" => "jlong",
		"Int" => "jint",
		"Boolean" => "jboolean",
		"ByteBuffer" => "JByteBuffer<'local>",
		other => panic!("the JNI pin has no JNI type for the Kotlin {other}"),
	}
}

fn native_methods() -> Vec<(String, String)> {
	NATIVE
		.lines()
		.filter_map(|line| line.trim().strip_prefix("external fun "))
		.map(|declaration| {
			let (name, rest) =
				declaration.split_once('(').expect("a parameter list");
			let (parameters, answer) =
				rest.rsplit_once(')').expect("a closing parenthesis");
			let parameters: String = parameters
				.split(", ")
				.filter_map(|parameter| parameter.split_once(": "))
				.map(|(name, kind)| format!("{name}:{},", jni_type(kind)))
				.collect();
			let answer = answer
				.strip_prefix(": ")
				.map(|kind| format!("->{}", jni_type(kind)))
				.unwrap_or_default();
			(
				name.to_owned(),
				format!("_this:JObject<'local>,{parameters}){answer}{{"),
			)
		})
		.collect()
}

fn between<'a>(source: &'a str, start: &str, end: &str) -> Vec<&'a str> {
	source
		.match_indices(start)
		.filter_map(|(at, _)| source[at + start.len()..].split(end).next())
		.collect()
}

fn position(source: &str, text: &str) -> usize {
	squashed(source)
		.find(&squashed(text))
		.unwrap_or_else(|| panic!("no `{text}` any more"))
}

fn screaming_snake_as_camel(name: &str) -> String {
	let camel = camel_case(&name.to_lowercase());
	camel[..1].to_uppercase() + &camel[1..]
}

#[test]
fn every_native_method_is_exported_with_the_parameters_kotlin_passes() {
	let methods = native_methods();
	assert_eq!(
		methods
			.iter()
			.map(|(name, _)| name.as_str())
			.collect::<Vec<_>>(),
		["nativePcm", "nativeEnded", "nativeReleased", "nativeHidden"],
		"VoiceNative.kt declares other native methods; an internal one would be renamed by Kotlin and never found"
	);
	let bridge = squashed(BRIDGE);
	for (method, signature) in methods {
		let symbol = symbol(&method);
		let exported = format!("#[no_mangle]pubextern\"system\"fn{symbol}");
		let at = bridge
			.find(&exported)
			.unwrap_or_else(|| panic!("android.rs exports no {symbol}"));
		let declared = &bridge[at + exported.len()..];
		let declared = &declared[..=declared.find('{').expect("a body")];
		let declared = declared
			.strip_prefix("<'local,>(env:JNIEnv<'local>,")
			.or_else(|| declared.strip_prefix("<'local,>(_env:JNIEnv<'local>,"))
			.unwrap_or_else(|| panic!("{symbol} takes no JNIEnv first"));
		assert_eq!(declared, signature, "{symbol}");
	}
}

#[test]
fn the_native_methods_are_looked_up_in_the_library_that_defines_them() {
	assert!(squashed(NATIVE).contains("System.loadLibrary(\"open_grind_lib\")"));
}

#[test]
fn a_panic_never_crosses_into_java() {
	let bridge = squashed(BRIDGE);
	for (method, _) in native_methods() {
		let at = bridge.find(&symbol(&method)).expect("exported");
		let body = bridge[at..]
			.split("#[no_mangle]")
			.next()
			.unwrap_or_default();
		assert!(
			body.contains("guarded(session,") || body.contains("catch_unwind("),
			"{method} runs outside catch_unwind"
		);
	}
}

#[test]
fn every_code_kotlin_ends_a_capture_with_means_the_same_in_rust() {
	let mut codes = 0;
	for line in braced_block(END, "CaptureEnd.kt", "enum class CaptureEnd")
		.lines()
		.map(str::trim)
	{
		let Some((name, code)) = line
			.strip_suffix("),")
			.and_then(|constant| constant.split_once('('))
		else {
			continue;
		};
		let code = code.parse().expect("a numeric code");
		assert_eq!(
			format!("{:?}", CaptureEnd::from_code(code)),
			screaming_snake_as_camel(name)
		);
		codes += 1;
	}
	assert_eq!(codes, 9, "CaptureEnd.kt is no longer read in full");
}

#[test]
fn every_state_kotlin_answers_with_is_understood() {
	let states = between(STATE, "(\"", "\")");
	assert_eq!(
		states,
		[
			"granted",
			"justGranted",
			"declined",
			"blocked",
			"noMicrophone",
			"muted",
			"hidden"
		]
	);
	let answers: Vec<_> = states.into_iter().map(access_of).collect();
	assert_eq!(
		answers,
		[
			Ok(Access::Granted),
			Ok(Access::JustGranted),
			Ok(Access::Declined),
			Ok(Access::Blocked),
			Err(OpenError::NoMicrophone),
			Err(OpenError::Muted),
			Err(OpenError::Hidden),
		]
	);
	assert!(squashed(PLUGIN)
		.contains("JSObject().apply{put(\"state\",state.wire)}"));
	assert!(squashed(BRIDGE).contains("structAccessResponse{state:String,}"));
}

#[test]
fn the_plugin_and_its_commands_are_found_where_rust_looks_for_them() {
	assert!(squashed(BRIDGE).contains(&format!(
		"register_android_plugin(\"{}\",\"VoicePlugin\"",
		kotlin_package(PLUGIN, "VoicePlugin.kt")
	)));
	assert!(spaced_match(PLUGIN, "@TauriPlugin class VoicePlugin(").is_some());
	for command in ["access", "start", "setGestureExclusion"] {
		assert!(
			BRIDGE.contains(&format!("\"{command}\"")),
			"android.rs never calls {command}"
		);
		assert!(
			spaced_match(
				PLUGIN,
				&format!("@Command fun {command}(invoke: Invoke)")
			)
			.is_some(),
			"VoicePlugin.kt has no command {command}"
		);
	}
}

#[test]
fn kotlin_reads_the_arguments_rust_sends() {
	for (kotlin, rust) in [
		("StartArgs", "StartRequest"),
		("GestureRectArgs", "pub struct GestureRect"),
		("GestureExclusionArgs", "struct GestureExclusion"),
	] {
		let args = braced_block(
			PLUGIN,
			"VoicePlugin.kt",
			&format!("@InvokeArg internal class {kotlin}"),
		);
		let sent: Vec<_> = braced_block(BRIDGE, "android.rs", rust)
			.lines()
			.filter_map(|line| line.trim().split_once(':'))
			.map(|(name, _)| name.trim_start_matches("pub ").to_owned())
			.collect();
		let read: Vec<_> = args
			.lines()
			.filter_map(|line| line.trim().strip_prefix("var "))
			.filter_map(|line| line.split_once(':'))
			.map(|(name, _)| name.to_owned())
			.collect();
		assert!(!sent.is_empty(), "{rust}");
		assert_eq!(sent, read, "{kotlin}");
	}
}

#[test]
fn the_app_may_record_but_the_page_and_the_background_may_not() {
	manifest_element("uses-permission", "android.permission.RECORD_AUDIO");
	for forbidden in [
		"android.permission.MODIFY_AUDIO_SETTINGS",
		"android.permission.FOREGROUND_SERVICE_MICROPHONE",
	] {
		assert!(!MANIFEST.contains(forbidden), "{forbidden}");
	}
}

#[test]
fn a_device_without_a_microphone_can_still_install_the_app() {
	let feature =
		manifest_element("uses-feature", "android.hardware.microphone");
	assert_eq!(xml_attribute(feature, "android:required"), Some("false"));
}

#[test]
fn leaving_the_activity_ends_the_capture_before_anything_else_stops() {
	let stop =
		braced_block(ACTIVITY, "AppActivity.kt", "override fun onStop()");
	assert!(
		position(stop, "VoiceScreen.onStop(this)")
			< position(stop, "super.onStop()")
	);
	let start =
		braced_block(ACTIVITY, "AppActivity.kt", "override fun onStart()");
	position(start, "VoiceScreen.onStart(this)");

	position(
		braced_block(SCREEN, "VoiceScreen.kt", "fun onStop("),
		"if (presence.onStop(activity)) hide(activity)",
	);
	let hide = braced_block(SCREEN, "VoiceScreen.kt", "private fun hide(");
	assert!(
		position(hide, "VoiceCapture.endAll(CaptureEnd.HIDDEN)")
			< position(hide, "VoiceNative.nativeHidden()")
	);
}

#[test]
fn a_hidden_window_ends_the_capture_before_android_stops_the_activity() {
	position(
		braced_block(SCREEN, "VoiceScreen.kt", "internal fun onWindowHidden("),
		"if (presence.onWindowHidden(activity)) hide(activity)",
	);
	position(
		braced_block(
			WINDOW_WATCH,
			"WindowWatch.kt",
			"override fun onWindowVisibilityChanged(visibility: Int)",
		),
		"if (visibility == VISIBLE) VoiceScreen.onWindowShown(activity) else VoiceScreen.onWindowHidden(activity)",
	);
	let create =
		braced_block(ACTIVITY, "AppActivity.kt", "override fun onCreate(");
	assert!(
		position(create, "super.onCreate(savedInstanceState)")
			< position(create, "VoiceScreen.onCreate(this)")
	);
}

#[test]
fn the_window_is_watched_from_where_the_page_replacing_the_content_cannot_reach(
) {
	position(
		braced_block(SCREEN, "VoiceScreen.kt", "fun onCreate("),
		"(activity.window.decorView as ViewGroup).addView(WindowWatch(activity))",
	);
}

#[test]
fn losing_the_focus_to_a_dialog_or_a_split_screen_ends_nothing() {
	for (file, source) in [
		("VoiceScreen.kt", SCREEN),
		("WindowWatch.kt", WINDOW_WATCH),
		("VoicePlugin.kt", PLUGIN),
	] {
		for signal in ["Focus", "onPause"] {
			assert!(!source.contains(signal), "{file} listens to {signal}");
		}
	}
	assert!(!ACTIVITY.contains("onPause"));
}

#[test]
fn the_screen_stays_on_only_while_the_microphone_is_in_use() {
	for (act, flag) in [
		("internal fun keepOn(", "addFlags"),
		("internal fun letTurnOff(", "clearFlags"),
	] {
		position(
			braced_block(SCREEN, "VoiceScreen.kt", act),
			&format!(
				"activity?.window?.{flag}(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)"
			),
		);
	}
	let start = braced_block(CAPTURE, "VoiceCapture.kt", "fun start(");
	assert!(
		position(start, "live.add(capture)")
			< position(start, "VoiceScreen.keepOn()")
	);
	let run = braced_block(CAPTURE, "VoiceCapture.kt", "private fun run()");
	assert!(
		position(run, "live.remove(this)")
			< position(
				run,
				"mainThread.post { if (live.isEmpty()) VoiceScreen.letTurnOff() }"
			)
	);
	position(
		braced_block(SCREEN, "VoiceScreen.kt", "private fun hide("),
		"letTurnOff(activity)",
	);
	assert_eq!(CAPTURE.matches("keepOn").count(), 1);
}

#[test]
fn a_capture_whose_thread_cannot_start_leaves_nothing_behind() {
	let start = braced_block(CAPTURE, "VoiceCapture.kt", "fun start(");
	let starting = position(
		start,
		"try {
			thread(name = \"voice-capture\") { capture.run() }
		} catch (e: Throwable) {
			live.remove(capture)
			if (live.isEmpty()) VoiceScreen.letTurnOff()
			throw e
		}",
	);
	assert!(position(start, "live.add(capture)") < starting);
	assert!(position(start, "VoiceScreen.keepOn()") < starting);
	assert_eq!(CAPTURE.matches("thread(name").count(), 1);
}

#[test]
fn a_blocked_app_op_is_seen_on_every_android_version() {
	assert!(!MICROPHONE.contains("SDK_INT"));
	position(
		MICROPHONE,
		"fun isBlocked(): Boolean = recordingOp() == RecordingOp.REFUSED",
	);
	position(
		MICROPHONE,
		"audio.isMicrophoneMute || recordingOp() == RecordingOp.SILENCED",
	);
	position(
		MICROPHONE,
		"RecordingOp.of(context.getSystemService(AppOpsManager::class.java).checkOpNoThrow(AppOpsManager.OPSTR_RECORD_AUDIO",
	);
	position(
		braced_block(
			PLUGIN,
			"VoicePlugin.kt",
			"private fun permittedState() = when",
		),
		"microphone.isBlocked() -> MicrophoneState.BLOCKED
		microphone.isMuted() -> MicrophoneState.MUTED",
	);
	position(
		braced_block(CAPTURE, "VoiceCapture.kt", "private fun obstacle()"),
		"!microphone.isPermitted() || microphone.isBlocked() -> CaptureEnd.BLOCKED",
	);
}

#[test]
fn a_refusal_outlives_the_process_and_is_forgotten_once_granted() {
	position(
		PLUGIN,
		"MicrophonePermission(RefusalMemory(firstActivity.applicationContext))",
	);
	position(
		braced_block(PLUGIN, "VoicePlugin.kt", "fun access("),
		"else -> { permission.onGranted() resolve(invoke, permittedState()) }",
	);
	let ask = braced_block(
		PLUGIN,
		"VoicePlugin.kt",
		"private fun requestPermission(",
	);
	assert!(
		position(ask, "permission.onAsked(showsRationale = showsRationale(activity), nowMs = SystemClock.elapsedRealtime())")
			< position(ask, "activity.launchPermissionRequest")
	);
	position(ask, "permission.onAnswered(isGranted = granted, showsRationale = showsRationale(activity), nowMs = SystemClock.elapsedRealtime(),)");
	for storage in [
		"getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE)",
		"getBoolean(WAS_EVER_REFUSED, false)",
		"putBoolean(WAS_EVER_REFUSED, value).apply()",
	] {
		position(MEMORY, storage);
	}
}

#[test]
fn a_capture_is_refused_by_rust_before_the_microphone_is_stopped() {
	let end = braced_block(CAPTURE, "VoiceCapture.kt", "private fun end(");
	assert!(
		position(end, "VoiceNative.nativeEnded(session, reason.code)")
			< position(end, "recording.stop()")
	);
}

#[test]
fn the_screen_is_checked_again_once_the_microphone_is_on() {
	let capture =
		braced_block(CAPTURE, "VoiceCapture.kt", "private fun capture()");
	let started = position(capture, "opened.startRecording()");
	assert!(started < position(capture, "!VoiceScreen.isVisible"));
	position(
		capture,
		"if (!VoiceNative.isWanted(session, pcm)) return@withOtherMediaPaused
		opened.startRecording()",
	);
	position(
		braced_block(CAPTURE, "VoiceCapture.kt", "private fun obstacle()"),
		"!VoiceScreen.isVisible -> CaptureEnd.HIDDEN",
	);
}

#[test]
fn rust_is_asked_before_the_microphone_is_opened_and_while_audio_is_held_back()
{
	let capture =
		braced_block(CAPTURE, "VoiceCapture.kt", "private fun capture()");
	assert!(
		position(
			capture,
			"if (!VoiceNative.isWanted(session, pcm)) return
			withOtherMediaPaused"
		) < position(capture, "open()")
	);
	position(
		braced_block(CAPTURE, "VoiceCapture.kt", "private fun read("),
		"CaptureGate.Verdict.HOLD_BACK -> VoiceNative.isWanted(session, pcm)
		CaptureGate.Verdict.PASS_ON -> VoiceNative.nativePcm(session, pcm, bytes)
		}
		if (!isWanted) return",
	);
}

#[test]
fn the_release_is_reported_only_after_the_microphone_is_released() {
	let run = braced_block(CAPTURE, "VoiceCapture.kt", "private fun run()");
	assert!(
		position(run, "capture()")
			< position(run, "VoiceNative.nativeReleased(session)")
	);
	position(run, "finally { live.remove(this)");
	let capture =
		braced_block(CAPTURE, "VoiceCapture.kt", "private fun capture()");
	let cleanup = position(capture, "} finally {");
	assert!(cleanup < position(capture, "opened.release()"));
	assert!(
		position(capture, "opened.release()")
			< position(capture, "VoiceNative.wipe(session, pcm)")
	);
}

#[test]
fn the_microphone_records_what_the_encoder_expects() {
	let capture = squashed(CAPTURE);
	let rate = between(CAPTURE, "const val SAMPLE_RATE = ", "\n");
	assert_eq!(rate, ["16_000"]);
	assert_eq!(rate[0].replace('_', "").parse(), Ok(SAMPLE_RATE));
	for setting in [
		".setSampleRate(SAMPLE_RATE)",
		".setEncoding(AudioFormat.ENCODING_PCM_16BIT)",
		".setChannelMask(AudioFormat.CHANNEL_IN_MONO)",
		".setAudioSource(MediaRecorder.AudioSource.MIC)",
	] {
		assert!(capture.contains(setting), "{setting}");
	}
}

#[test]
fn no_other_app_may_listen_along() {
	assert!(CAPTURE.contains("setPrivacySensitive(true)"));
}

#[test]
fn reading_never_blocks_past_the_kill_switch() {
	let reads = between(CAPTURE, "opened.read(", ")");
	assert_eq!(reads, ["pcm, pcm.capacity("]);
	assert!(CAPTURE.contains(
		"opened.read(pcm, pcm.capacity(), AudioRecord.READ_NON_BLOCKING)"
	));
}

#[test]
fn audio_stays_out_of_files_and_logs() {
	for (file, source) in [
		("VoiceCapture.kt", CAPTURE),
		("VoiceNative.kt", NATIVE),
		("VoicePlugin.kt", PLUGIN),
		("VoiceScreen.kt", SCREEN),
	] {
		for outlet in ["java.io", "android.util.Log", "Logger", "println"] {
			assert!(!source.contains(outlet), "{file} uses {outlet}");
		}
	}
}

use crate::pin_support::{braced_block, squashed};

const IOS: &str = include_str!("ios.rs");

fn block(header: &str) -> String {
	squashed(braced_block(IOS, "ios.rs", header))
}

fn position(source: &str, text: &str) -> usize {
	source
		.find(&squashed(text))
		.unwrap_or_else(|| panic!("ios.rs has no `{text}` there any more"))
}

#[test]
fn voice_over_can_speak_while_a_message_is_recorded() {
	let spoken = block("if screen.spoken");
	assert!(spoken.contains("AVAudioSessionCategoryPlayAndRecord"));
	assert!(spoken.contains("AVAudioSessionCategoryOptions::DefaultToSpeaker"));
	assert!(
		spoken.contains("AVAudioSessionCategoryOptions::AllowBluetoothA2DP"),
		"VoiceOver would leave Bluetooth headphones for the loudspeaker"
	);
	assert!(
		block("fn screen(").contains(&squashed(
			"spoken: UIAccessibilityIsVoiceOverRunning(),"
		)),
		"the session no longer asks whether VoiceOver is running"
	);
}

#[test]
fn nothing_plays_while_a_message_is_recorded_without_voice_over() {
	let silent = squashed(
		IOS.split_once("if screen.spoken")
			.expect("ios.rs chooses the category by VoiceOver")
			.1,
	);
	let silent = &silent[position(&silent, "} else {")..];
	assert!(silent.starts_with(&squashed(
		"} else {
			Purpose {
				category: unsafe { AVAudioSessionCategoryRecord },
				options: AVAudioSessionCategoryOptions::empty(),
			}
		}"
	)));
}

#[test]
fn the_screen_stays_awake_for_as_long_as_the_recording_is_kept() {
	let open = block("fn open(");
	let keep = position(&open, "let awake = AwakeScreen::keep(&self.app);");
	let record =
		position(&open, "record(feed, (background, awake), move |feed| {");
	assert!(keep < record);
	assert!(block("fn keep(").contains("setIdleTimerDisabled(true)"));
	let drop = block("impl<R: Runtime> Drop for AwakeScreen<R>");
	let released = position(&drop, "= lock(&WAKEFULNESS).release();");
	let restored = position(&drop, "setIdleTimerDisabled(disabled)");
	assert!(released < restored);
}

#[test]
fn other_apps_are_not_silenced_for_a_session_that_ended_meanwhile() {
	let open = block("fn open(");
	let asked =
		"feed.still_wanted()?; let session = ActiveSession::begin(screen)?;";
	position(&open, asked);
	position(
		&open,
		"feed.still_wanted()?; let queue = Queue::new(feed)?; queue.start()?;",
	);
}

#[test]
fn a_start_in_the_background_is_refused_as_hidden() {
	let open = block("fn open(");
	let watched = position(&open, "watch_for_background(&feed)");
	let looked = position(&open, "let screen = self.screen()?;");
	let hidden = position(
		&open,
		"if screen.hidden { feed.fail(CaptureFailure::Hidden); }",
	);
	assert!(watched < looked && looked < hidden);
	assert!(hidden < position(&open, "record(feed"));
}

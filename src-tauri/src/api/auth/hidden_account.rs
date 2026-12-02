use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::sync::oneshot;
use tokio::time::{timeout_at, Instant};

use crate::error::AppError;

pub(super) const RELEASE_LIMIT: Duration = Duration::from_secs(20);
const CLEAR_RESERVE: Duration = Duration::from_secs(5);
const REQUEST_EVENT: &str = "auth:release-hidden-account";

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
	Release,
	Clear,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Request {
	id: u64,
	phase: Phase,
	remaining_ms: u128,
}

#[derive(Default)]
pub struct HiddenAccountRequests {
	asked: AtomicU64,
	open: Mutex<Option<(u64, oneshot::Sender<()>)>>,
}

impl HiddenAccountRequests {
	fn open(&self) -> (u64, oneshot::Receiver<()>) {
		let id = self.asked.fetch_add(1, Ordering::SeqCst) + 1;
		let (answer, answered) = oneshot::channel();
		*self.open.lock().unwrap() = Some((id, answer));
		(id, answered)
	}

	fn take(&self, id: u64) -> Option<oneshot::Sender<()>> {
		let mut open = self.open.lock().unwrap();
		match open.take() {
			Some((asked, answer)) if asked == id => Some(answer),
			kept => {
				*open = kept;
				None
			}
		}
	}
}

#[tauri::command]
pub fn hidden_account_released(
	requests: tauri::State<'_, HiddenAccountRequests>,
	id: u64,
) {
	if let Some(answer) = requests.take(id) {
		let _ = answer.send(());
	}
}

pub(crate) async fn end_hidden_session<R, End, Ended>(
	app: &AppHandle<R>,
	client: &grindr::GrindrClient,
	end: End,
) -> Result<(), AppError>
where
	R: Runtime,
	End: FnOnce(Instant) -> Ended,
	Ended: Future<Output = Result<(), AppError>>,
{
	if client.session_receiver().borrow().is_none() {
		return Ok(());
	}
	let deadline = Instant::now() + RELEASE_LIMIT;
	let release_deadline = deadline - CLEAR_RESERVE;
	ask(app, Phase::Release, release_deadline).await;
	let ended = end(release_deadline).await;
	ask(app, Phase::Clear, deadline).await;
	ended
}

async fn ask<R: Runtime>(app: &AppHandle<R>, phase: Phase, deadline: Instant) {
	let remaining = deadline.saturating_duration_since(Instant::now());
	if remaining.is_zero() {
		tracing::warn!(
			"[auth] no time left for the {phase:?} of a hidden account"
		);
		return;
	}
	let requests = app.state::<HiddenAccountRequests>();
	let (id, answered) = requests.open();
	let request = Request {
		id,
		phase,
		remaining_ms: remaining.as_millis(),
	};
	let in_time = match app.emit(REQUEST_EVENT, request) {
		Ok(()) => timeout_at(deadline, answered)
			.await
			.is_ok_and(|answer| answer.is_ok()),
		Err(e) => {
			tracing::warn!("[auth] could not ask for the {phase:?}: {e}");
			false
		}
	};
	drop(requests.take(id));
	if !in_time {
		tracing::warn!("[auth] the {phase:?} of a hidden account ran out");
	}
}

#[cfg(test)]
mod tests;

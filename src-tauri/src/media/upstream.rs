use std::sync::Arc;

use grindr::{
	GrindrClient, GrindrError, MediaFetcher, MediaRequest, MediaResponse,
};
use tauri::http::{Response, StatusCode};
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::OwnedSemaphorePermit;

use crate::state::AppState;

use super::cache::CachedMedia;
use super::response::{deliver, deliverable_status, refused, Freshness};
use super::target::host_of;
use super::MediaProxy;

pub enum FetchError {
	Busy,
	Oversized,
	Upstream(GrindrError),
}

fn detail_of(error: &FetchError) -> String {
	match error {
		FetchError::Busy => "no client".to_owned(),
		FetchError::Oversized => "media body exceeds its size limit".to_owned(),
		FetchError::Upstream(error) => without_url(error.to_string()),
	}
}

fn classify(error: GrindrError) -> FetchError {
	match error {
		GrindrError::MediaTooLarge { .. } => FetchError::Oversized,
		error => FetchError::Upstream(error),
	}
}

pub async fn admit<R: Runtime>(
	app: &AppHandle<R>,
) -> Result<(OwnedSemaphorePermit, GrindrClient), FetchError> {
	let fetches = Arc::clone(&app.state::<MediaProxy>().fetches);
	let permit = fetches
		.acquire_owned()
		.await
		.map_err(|_| FetchError::Busy)?;
	let client = app
		.state::<AppState>()
		.client()
		.cloned()
		.map_err(|_| FetchError::Busy)?;
	Ok((permit, client))
}

pub async fn fetch<R: Runtime>(
	app: &AppHandle<R>,
	url: &str,
	fetcher: MediaFetcher,
	max_bytes: usize,
) -> Result<MediaResponse, FetchError> {
	let (_permit, client) = admit(app).await?;
	client
		.fetch_media(MediaRequest {
			url,
			range: None,
			max_bytes,
			fetcher,
		})
		.await
		.map_err(classify)
}

pub fn without_url(mut message: String) -> String {
	const MARKER: &str = " for url (";
	let Some(start) = message.find(MARKER) else {
		return message;
	};
	let rest = start + MARKER.len();
	match message[rest..].find(')') {
		Some(end) => message.replace_range(start..rest + end + 1, ""),
		None => message.truncate(start),
	}
	message
}

pub struct GatewayFailure {
	pub status: StatusCode,
	pub detail: String,
}

impl GatewayFailure {
	pub fn timed_out(detail: String) -> Self {
		Self {
			status: StatusCode::GATEWAY_TIMEOUT,
			detail,
		}
	}
}

fn gateway_status(error: &FetchError) -> StatusCode {
	match error {
		FetchError::Upstream(GrindrError::Timeout(_)) => {
			StatusCode::GATEWAY_TIMEOUT
		}
		_ => StatusCode::BAD_GATEWAY,
	}
}

pub fn refusal_detail(error: FetchError) -> Result<GatewayFailure, StatusCode> {
	match error {
		FetchError::Busy => Err(StatusCode::SERVICE_UNAVAILABLE),
		FetchError::Upstream(GrindrError::InvalidRequest(_)) => {
			Err(StatusCode::BAD_REQUEST)
		}
		error => Ok(GatewayFailure {
			status: gateway_status(&error),
			detail: detail_of(&error),
		}),
	}
}

pub fn refusal(error: FetchError, url: &str) -> Response<Vec<u8>> {
	match refusal_detail(error) {
		Err(status) => refused(status),
		Ok(failure) => {
			tracing::warn!(
				"[media] fetch failed for {}: {}",
				host_of(url),
				failure.detail
			);
			refused(failure.status)
		}
	}
}

pub fn deliver_upstream(
	fetched: MediaResponse,
	is_head: bool,
) -> Response<Vec<u8>> {
	let Some(status) = deliverable_status(fetched.status) else {
		return refused(StatusCode::BAD_GATEWAY);
	};
	let media = CachedMedia {
		content_type: fetched.content_type,
		body: fetched.body,
	};
	deliver(&media, status, is_head, Freshness::Uncacheable)
}

#[cfg(test)]
mod tests {
	use super::super::MAX_MEDIA_BYTES;
	use super::*;

	#[test]
	fn only_the_ceiling_error_itself_marks_a_file_oversized() {
		assert!(matches!(
			classify(GrindrError::MediaTooLarge {
				max_bytes: MAX_MEDIA_BYTES
			}),
			FetchError::Oversized
		));
		assert!(matches!(
			classify(GrindrError::Http("connection reset".to_owned())),
			FetchError::Upstream(_)
		));
		assert!(matches!(
			classify(GrindrError::Http(format!(
				"media body exceeds {MAX_MEDIA_BYTES} bytes"
			))),
			FetchError::Upstream(_)
		));
	}

	#[test]
	fn a_signed_url_never_survives_into_the_log_line() {
		let signed = "https://d3.cloudfront.net/a.mp4?Expires=1&Signature=SECRET&Key-Pair-Id=K1";

		assert_eq!(
			without_url(format!(
				"error sending request for url ({signed}): connection reset"
			)),
			"error sending request: connection reset"
		);
		assert_eq!(
			without_url(format!("operation timed out for url ({signed})")),
			"operation timed out"
		);
		assert_eq!(
			without_url(format!("truncated for url ({signed}")),
			"truncated"
		);
		assert_eq!(
			without_url("connection reset by peer".to_owned()),
			"connection reset by peer"
		);
	}

	#[test]
	fn what_gets_logged_never_carries_the_signed_query() {
		let signed = "https://d3.cloudfront.net/a.mp4?Signature=SECRET";

		let detail = refusal_detail(FetchError::Upstream(GrindrError::Http(
			format!("error sending request for url ({signed}): reset"),
		)))
		.expect("an upstream failure is logged")
		.detail;

		assert_eq!(detail, "HTTP error: error sending request: reset");
		assert!(!detail.contains("SECRET"));
	}

	#[test]
	fn each_failure_maps_to_the_status_the_webview_should_see() {
		let cases = [
			(FetchError::Busy, StatusCode::SERVICE_UNAVAILABLE),
			(
				FetchError::Upstream(
					GrindrError::InvalidRequest(String::new()),
				),
				StatusCode::BAD_REQUEST,
			),
			(FetchError::Oversized, StatusCode::BAD_GATEWAY),
			(
				FetchError::Upstream(GrindrError::Http("reset".to_owned())),
				StatusCode::BAD_GATEWAY,
			),
			(
				FetchError::Upstream(GrindrError::Timeout(
					grindr::TimeoutPhase::Headers,
				)),
				StatusCode::GATEWAY_TIMEOUT,
			),
		];
		for (error, status) in cases {
			let response = refusal(error, "https://cdns.grindr.com/x");
			assert_eq!(response.status(), status);
			assert!(response.body().is_empty());
		}
	}

	#[test]
	fn upstream_redirects_never_leave() {
		let redirect = MediaResponse {
			status: 302,
			content_type: None,
			content_range: None,
			accept_ranges: None,
			body: grindr::Bytes::new(),
		};
		assert_eq!(
			deliver_upstream(redirect, false).status(),
			StatusCode::BAD_GATEWAY
		);
	}
}

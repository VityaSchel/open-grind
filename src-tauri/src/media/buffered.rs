use std::future::Future;
use std::time::Duration;

use grindr::{Bytes, MediaFetcher, MediaResponse};
use tauri::http::{Response, StatusCode};
use tauri::{AppHandle, Manager, Runtime};
use tokio::time::{timeout_at, Instant};

use super::cache::{cache_key, CachedMedia};
use super::failures::MediaFailure;
use super::range::deliver_ranged;
use super::response::{deliverable_status, refused, Freshness};
use super::stream::serve_streamed_until;
use super::target::host_of;
use super::upstream::{
	deliver_upstream, detail_of, fetch, fetch_at_most, refusal, serve_windowed,
	Fallback, FetchError,
};
use super::{
	MediaProxy, ANDROID_ANSWER_DEADLINE, MAX_MEDIA_BYTES, STREAMING_PLATFORM,
};

pub async fn serve_buffered<R: Runtime>(
	app: &AppHandle<R>,
	url: &str,
	fetcher: MediaFetcher,
	range: Option<&str>,
	is_head: bool,
) -> Response<Vec<u8>> {
	let deadline = STREAMING_PLATFORM.then_some(ANDROID_ANSWER_DEADLINE);
	serve_buffered_within(app, url, fetcher, range, is_head, deadline).await
}

async fn serve_buffered_within<R: Runtime>(
	app: &AppHandle<R>,
	url: &str,
	fetcher: MediaFetcher,
	range: Option<&str>,
	is_head: bool,
	deadline: Option<Duration>,
) -> Response<Vec<u8>> {
	let until = deadline.map(|deadline| Instant::now() + deadline);
	let freshness = Freshness::of(url);
	let key = cache_key(url).to_owned();
	let proxy = app.state::<MediaProxy>();
	let epoch = proxy.epoch();

	if let Some(hit) = proxy.cached(&key).await {
		return deliver_ranged(&hit, range, is_head, freshness);
	}
	if proxy.windowed.lock().await.contains(&key) {
		return serve_windowed(app, url, fetcher, range, is_head).await;
	}

	let Some(flight) = within(until, proxy.flights.acquire(&key)).await else {
		return late(&proxy, &key, url).await;
	};
	if let Some(hit) = proxy.cached(&key).await {
		return deliver_ranged(&hit, range, is_head, freshness);
	}
	if proxy.windowed.lock().await.contains(&key) {
		drop(flight);
		return serve_windowed(app, url, fetcher, range, is_head).await;
	}

	let fetched = match within(until, fetch(app, url, fetcher, None)).await {
		None => return late(&proxy, &key, url).await,
		Some(Ok(fetched)) => fetched,
		Some(Err(error)) => {
			return match Fallback::pick(STREAMING_PLATFORM, &error, fetcher) {
				Fallback::Stream if !is_head => {
					drop(flight);
					streamed_instead(app, url, fetcher, range, until).await
				}
				Fallback::Window => {
					tracing::warn!(
						"[media] {} falls back to windowed: {}",
						host_of(url),
						detail_of(&error)
					);
					let mut windowed = proxy.windowed.lock().await;
					if matches!(error, FetchError::Oversized) {
						windowed.always(key);
					} else {
						windowed.for_now(key);
					}
					drop(windowed);
					drop(flight);
					serve_windowed(app, url, fetcher, range, is_head).await
				}
				Fallback::Stream | Fallback::Refuse => {
					let failure = MediaFailure::of_error(&error, url);
					proxy.failures.lock().await.record(&key, failure);
					refusal(error, url)
				}
			};
		}
	};

	settle(&proxy, &key, url, fetched, range, is_head, epoch).await
}

async fn within<F: Future>(
	until: Option<Instant>,
	work: F,
) -> Option<F::Output> {
	match until {
		Some(until) => timeout_at(until, work).await.ok(),
		None => Some(work.await),
	}
}

async fn streamed_instead<R: Runtime>(
	app: &AppHandle<R>,
	url: &str,
	fetcher: MediaFetcher,
	range: Option<&str>,
	until: Option<Instant>,
) -> Response<Vec<u8>> {
	let served = serve_streamed_until(app, url, fetcher, range, until).await;
	if let Some(failure) = served.failure {
		let proxy = app.state::<MediaProxy>();
		proxy.failures.lock().await.record(cache_key(url), failure);
	}
	served.response
}

async fn late(proxy: &MediaProxy, key: &str, url: &str) -> Response<Vec<u8>> {
	tracing::warn!("[media] {} did not answer in time", host_of(url));
	proxy
		.failures
		.lock()
		.await
		.record(key, MediaFailure::late(url));
	refused(StatusCode::GATEWAY_TIMEOUT)
}

pub async fn settle(
	proxy: &MediaProxy,
	key: &str,
	url: &str,
	fetched: MediaResponse,
	range: Option<&str>,
	is_head: bool,
	epoch: u64,
) -> Response<Vec<u8>> {
	match remember(proxy, key, url, fetched, epoch).await {
		Ok(media) => deliver_ranged(&media, range, is_head, Freshness::of(url)),
		Err(fetched) => deliver_upstream(fetched, is_head),
	}
}

async fn remember(
	proxy: &MediaProxy,
	key: &str,
	url: &str,
	fetched: MediaResponse,
	epoch: u64,
) -> Result<CachedMedia, MediaResponse> {
	if deliverable_status(fetched.status) != Some(StatusCode::OK) {
		let failure = MediaFailure::of_status(fetched.status, url);
		proxy.failures.lock().await.record(key, failure);
		return Err(fetched);
	}
	let media = CachedMedia {
		content_type: fetched.content_type,
		body: fetched.body,
	};
	if proxy.epoch() != epoch {
		return Ok(media);
	}
	proxy.cache.lock().await.put(key, media.clone());
	proxy.failures.lock().await.forget(key);
	Ok(media)
}

pub async fn read_photo<R: Runtime>(
	app: &AppHandle<R>,
	url: &str,
) -> Option<Bytes> {
	read_media(app, url, MediaFetcher::ImageLoader, MAX_MEDIA_BYTES)
		.await
		.ok()
}

pub async fn read_media<R: Runtime>(
	app: &AppHandle<R>,
	url: &str,
	fetcher: MediaFetcher,
	max_bytes: usize,
) -> Result<Bytes, MediaFailure> {
	if !url.starts_with("https://") {
		return Err(MediaFailure::refused(url));
	}
	let proxy = app.state::<MediaProxy>();
	let epoch = proxy.epoch();
	let key = cache_key(url);
	if let Some(hit) = proxy.cached(key).await {
		return Ok(hit.body);
	}
	let _flight = proxy.flights.acquire(key).await;
	if let Some(hit) = proxy.cached(key).await {
		return Ok(hit.body);
	}
	let fetched = match fetch_at_most(app, url, fetcher, None, max_bytes).await
	{
		Ok(fetched) => fetched,
		Err(error) => {
			let failure = MediaFailure::of_error(&error, url);
			proxy.failures.lock().await.record(key, failure.clone());
			return Err(failure);
		}
	};
	let status = fetched.status;
	remember(&proxy, key, url, fetched, epoch)
		.await
		.map(|media| media.body)
		.map_err(|_| MediaFailure::of_status(status, url))
}

#[cfg(test)]
mod tests {
	use std::sync::Arc;
	use std::time::Duration;

	use grindr::MediaFetcher;
	use tauri::http::{Response, StatusCode};
	use tauri::test::MockRuntime;
	use tauri::{AppHandle, Manager};
	use tokio::time::Instant;

	use super::super::cache::cache_key;
	use super::super::failures::FailureKind;
	use super::super::tests::{app_without_a_client, cache};
	use super::super::{MediaProxy, OFFICIAL_APP_REQUESTS_PER_HOST};
	use super::{
		read_media, read_photo, serve_buffered_within, settle, streamed_instead,
	};

	const PHOTO: &str = "https://cdns.grindr.com/images/thumb/320x320/ff";
	const DEADLINE: Duration = Duration::from_secs(25);

	async fn serve(
		app: &AppHandle<MockRuntime>,
		deadline: Option<Duration>,
	) -> Response<Vec<u8>> {
		serve_buffered_within(
			app,
			PHOTO,
			MediaFetcher::ImageLoader,
			None,
			false,
			deadline,
		)
		.await
	}

	async fn remembered(
		app: &AppHandle<MockRuntime>,
	) -> Option<(FailureKind, Option<&'static str>)> {
		let proxy = app.state::<MediaProxy>();
		let failures = proxy.failures.lock().await;
		failures
			.get(cache_key(PHOTO))
			.map(|failure| (failure.kind, failure.phase))
	}

	async fn assert_answered_as_a_timeout(app: &AppHandle<MockRuntime>) {
		let response =
			tokio::time::timeout(DEADLINE * 2, serve(app, Some(DEADLINE)))
				.await
				.expect("the deadline answers before the fetch does");

		assert_eq!(response.status(), StatusCode::GATEWAY_TIMEOUT);
		assert_eq!(remembered(app).await, Some((FailureKind::Timeout, None)));
	}

	async fn fall_back(
		app: &AppHandle<MockRuntime>,
		until: Option<Instant>,
	) -> Response<Vec<u8>> {
		streamed_instead(app, PHOTO, MediaFetcher::ImageLoader, None, until)
			.await
	}

	#[tokio::test(start_paused = true)]
	async fn a_stream_fallback_gets_only_the_time_the_photo_has_left() {
		let app = app_without_a_client();
		let slots = Arc::clone(&app.state::<MediaProxy>().fetches);
		let _taken = slots
			.acquire_many_owned(OFFICIAL_APP_REQUESTS_PER_HOST as u32)
			.await
			.unwrap();
		let left = Duration::from_secs(7);
		let started = Instant::now();

		let response = fall_back(app.handle(), Some(started + left)).await;

		assert_eq!(response.status(), StatusCode::GATEWAY_TIMEOUT);
		assert!(started.elapsed() >= left);
		assert!(started.elapsed() < left + Duration::from_secs(1));
		assert_eq!(
			remembered(app.handle()).await,
			Some((FailureKind::Timeout, None))
		);
	}

	#[tokio::test(start_paused = true)]
	async fn a_stream_fallback_refused_at_once_leaves_its_own_reason() {
		let app = app_without_a_client();
		let until = Instant::now() + DEADLINE;

		let response = fall_back(app.handle(), Some(until)).await;

		assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
		assert_eq!(
			remembered(app.handle()).await,
			Some((FailureKind::NotReady, None))
		);
	}

	#[tokio::test(start_paused = true)]
	async fn a_photo_queued_behind_the_same_fetch_times_out_at_the_deadline() {
		let app = app_without_a_client();
		let _other = app
			.state::<MediaProxy>()
			.flights
			.acquire(cache_key(PHOTO))
			.await;

		assert_answered_as_a_timeout(app.handle()).await;
	}

	#[tokio::test(start_paused = true)]
	async fn a_photo_waiting_for_a_fetch_slot_times_out_at_the_deadline() {
		let app = app_without_a_client();
		let slots = Arc::clone(&app.state::<MediaProxy>().fetches);
		let _taken = slots
			.acquire_many_owned(OFFICIAL_APP_REQUESTS_PER_HOST as u32)
			.await
			.unwrap();

		assert_answered_as_a_timeout(app.handle()).await;
	}

	#[tokio::test(start_paused = true)]
	async fn without_a_deadline_a_queued_photo_waits_its_turn() {
		let app = app_without_a_client();
		let other = app
			.state::<MediaProxy>()
			.flights
			.acquire(cache_key(PHOTO))
			.await;
		let handle = app.handle().clone();
		let waiting =
			tokio::spawn(async move { serve(&handle, None).await.status() });

		tokio::time::sleep(DEADLINE * 4).await;
		assert!(!waiting.is_finished());
		drop(other);

		assert_eq!(waiting.await.unwrap(), StatusCode::SERVICE_UNAVAILABLE);
	}

	#[tokio::test]
	async fn a_photo_already_shown_is_read_from_the_cache() {
		let app = app_without_a_client();
		cache(&app, PHOTO, b"jpegbytes").await;

		let read = read_photo(app.handle(), PHOTO).await;

		assert_eq!(read.as_deref(), Some(&b"jpegbytes"[..]));
	}

	#[tokio::test]
	async fn a_photo_that_cannot_be_fetched_reads_as_nothing() {
		let app = app_without_a_client();

		assert_eq!(read_photo(app.handle(), PHOTO).await, None);
	}

	#[tokio::test]
	async fn a_photo_that_is_not_https_reads_as_nothing() {
		let app = app_without_a_client();
		let plain = "http://cdns.grindr.com/images/thumb/320x320/ff";
		cache(&app, plain, b"jpegbytes").await;

		assert_eq!(read_photo(app.handle(), plain).await, None);
		assert_eq!(read_photo(app.handle(), "file:///etc/passwd").await, None);
	}

	const VOICE: &str = "https://cdns.grindr.com/grindr/chat/voice.aac";

	#[tokio::test]
	async fn cached_media_reads_whole_without_asking_upstream() {
		let app = app_without_a_client();
		cache(&app, VOICE, b"adts").await;

		let read =
			read_media(app.handle(), VOICE, MediaFetcher::MediaPlayer, 1024)
				.await;

		assert_eq!(read.as_deref(), Ok(&b"adts"[..]));
	}

	#[tokio::test]
	async fn media_that_cannot_be_fetched_says_why_and_is_remembered() {
		let app = app_without_a_client();

		let read =
			read_media(app.handle(), VOICE, MediaFetcher::MediaPlayer, 1024)
				.await;

		let failure = read.expect_err("no client to fetch with");
		assert_eq!(failure.kind, FailureKind::NotReady);
		assert_eq!(failure.host, "cdns.grindr.com");
		let proxy = app.state::<MediaProxy>();
		let remembered = proxy.failures.lock().await.get(cache_key(VOICE));
		assert_eq!(remembered, Some(failure));
	}

	#[tokio::test]
	async fn media_that_is_not_https_is_refused() {
		let app = app_without_a_client();
		let plain = "http://cdns.grindr.com/grindr/chat/voice.aac";
		cache(&app, plain, b"adts").await;

		let read =
			read_media(app.handle(), plain, MediaFetcher::MediaPlayer, 1024)
				.await;

		assert_eq!(
			read.map_err(|failure| failure.kind),
			Err(FailureKind::Refused)
		);
	}

	#[tokio::test]
	async fn media_fetched_across_a_sign_out_is_not_cached_again() {
		let app = app_without_a_client();
		let proxy = app.state::<MediaProxy>();
		let epoch = proxy.epoch();

		proxy.forget_everything().await;
		let response = settle(
			&proxy,
			cache_key(PHOTO),
			PHOTO,
			grindr::MediaResponse {
				status: 200,
				content_type: Some("image/jpeg".to_owned()),
				content_range: None,
				accept_ranges: None,
				body: grindr::Bytes::from_static(b"jpegbytes"),
			},
			None,
			false,
			epoch,
		)
		.await;

		assert_eq!(response.status(), StatusCode::OK);
		assert!(proxy.cached(cache_key(PHOTO)).await.is_none());
	}
}

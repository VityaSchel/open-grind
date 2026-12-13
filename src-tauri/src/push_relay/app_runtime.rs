use std::future::Future;
use std::pin::Pin;
use std::sync::mpsc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::pin_support::squashed;

const SLOW_ANSWER: Duration = Duration::from_millis(500);
const POOLED: Duration = Duration::from_millis(20);
const CALL_ENDS_AFTER: Duration = Duration::from_millis(100);

const NATIVE_GRINDR_CALLS: [(&str, &str); 2] = [
	("push_relay/android.rs", include_str!("android.rs")),
	(
		"push_poll/android.rs",
		include_str!("../push_poll/android.rs"),
	),
];

fn keep_alive_server() -> String {
	let (bound, address) = mpsc::channel();
	std::thread::spawn(move || {
		let runtime = tokio::runtime::Builder::new_current_thread()
			.enable_all()
			.build()
			.unwrap();
		runtime.block_on(async move {
			let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
			bound.send(listener.local_addr().unwrap()).unwrap();
			while let Ok((mut socket, _)) = listener.accept().await {
				tokio::spawn(async move {
					let mut request = vec![0u8; 4096];
					while let Ok(read) = socket.read(&mut request).await {
						if read == 0 {
							return;
						}
						if request[..read].starts_with(b"GET /slow") {
							tokio::time::sleep(SLOW_ANSWER).await;
						}
						let answered = socket
							.write_all(
								b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok",
							)
							.await;
						if answered.is_err() {
							return;
						}
					}
				});
			}
		});
	});
	format!("http://{}", address.recv().unwrap())
}

fn app_request_during_a_native_call(
	native_call: impl FnOnce(Pin<Box<dyn Future<Output = ()> + Send>>)
		+ Send
		+ 'static,
) -> Result<u16, String> {
	let base = keep_alive_server();
	let client = wreq::Client::builder().http1_only().build().unwrap();
	let app = tokio::runtime::Builder::new_multi_thread()
		.enable_all()
		.build()
		.unwrap();
	let (pooled, connection_pooled) = mpsc::channel();
	let native_client = client.clone();
	let native_url = format!("{base}/fast");
	let native = std::thread::spawn(move || {
		native_call(Box::pin(async move {
			let answered = native_client.get(native_url).send().await.unwrap();
			answered.bytes().await.unwrap();
			tokio::time::sleep(POOLED).await;
			pooled.send(()).unwrap();
			tokio::time::sleep(CALL_ENDS_AFTER).await;
		}));
	});
	connection_pooled.recv().unwrap();
	let during = app.block_on(async {
		client
			.get(format!("{base}/slow"))
			.send()
			.await
			.map(|answered| answered.status().as_u16())
			.map_err(|error| format!("{error:?}"))
	});
	native.join().unwrap();
	during
}

#[test]
fn a_native_call_on_its_own_runtime_kills_the_app_request_sharing_its_connection(
) {
	let during = app_request_during_a_native_call(|call| {
		tokio::runtime::Builder::new_current_thread()
			.enable_all()
			.build()
			.unwrap()
			.block_on(call);
	});
	let error = during.expect_err("the app request outlived the runtime");
	assert!(error.contains("SendRequest"), "{error}");
	assert!(
		error.contains("runtime dropped the dispatch task"),
		"{error}"
	);
}

#[test]
fn a_native_call_on_the_app_runtime_leaves_the_app_request_sharing_its_connection_working(
) {
	let during = app_request_during_a_native_call(|call| {
		tauri::async_runtime::block_on(call);
	});
	assert_eq!(during, Ok(200));
}

#[test]
fn every_native_grindr_call_runs_on_the_app_runtime_the_shared_client_lives_on()
{
	for (file, source) in NATIVE_GRINDR_CALLS {
		let source = squashed(source);
		assert!(
			!source.contains("tokio::runtime"),
			"{file} builds its own Tokio runtime, so the connections the shared GrindrClient opens there die with it and take the app's requests on them along"
		);
		assert!(
			source.contains("tauri::async_runtime::block_on("),
			"{file} no longer runs its Grindr call on the app runtime"
		);
	}
}

use std::panic::AssertUnwindSafe;
use std::sync::OnceLock;

use jni::objects::{JClass, JString};
use jni::sys::{jboolean, jstring};
use jni::JNIEnv;
use push_client::{
	ConfigError, Confirm, Credential, Destination, Lookup, PushClient, Record,
	Subscription, Update,
};

use super::{
	attested, check_reply, confirmation_reply, done_reply, keys_reply,
	registration_reply, update_reply, ServerOutcome, ServerReply,
};
use crate::push_server::PUSH_SERVER;

#[no_mangle]
pub extern "system" fn Java_org_opengrind_push_PushServer_nativeUrl<'local>(
	env: JNIEnv<'local>,
	_class: JClass<'local>,
) -> jstring {
	env.new_string(PUSH_SERVER.url)
		.map_or(std::ptr::null_mut(), JString::into_raw)
}

#[no_mangle]
pub extern "system" fn Java_org_opengrind_push_PushServer_nativeAttested<
	'local,
>(
	_env: JNIEnv<'local>,
	_class: JClass<'local>,
) -> jboolean {
	jboolean::from(attested(&PUSH_SERVER))
}

#[no_mangle]
pub extern "system" fn Java_org_opengrind_push_PushServer_nativeKeys<'local>(
	mut env: JNIEnv<'local>,
	_class: JClass<'local>,
) -> jstring {
	answer(&mut env, "keys", async |client| {
		keys_reply(client.keys().await)
	})
}

#[no_mangle]
pub extern "system" fn Java_org_opengrind_push_PushServer_nativeCheck<
	'local,
>(
	mut env: JNIEnv<'local>,
	_class: JClass<'local>,
	relay_key: JString<'local>,
) -> jstring {
	let Some(pinned) = text(&mut env, &relay_key) else {
		return unreadable(&mut env, "check");
	};
	answer(&mut env, "check", async |client| {
		check_reply(client.keys().await, &pinned)
	})
}

#[no_mangle]
pub extern "system" fn Java_org_opengrind_push_PushServer_nativeEnroll<
	'local,
>(
	mut env: JNIEnv<'local>,
	_class: JClass<'local>,
	to: JString<'local>,
	p256dh: JString<'local>,
	auth: JString<'local>,
) -> jstring {
	let Some(subscription) = web_push(
		&mut env,
		JavaSubscription {
			to: &to,
			p256dh: &p256dh,
			auth: &auth,
		},
	) else {
		return unreadable(&mut env, "enroll");
	};
	answer(&mut env, "enroll", async |client| {
		done_reply(client.enroll(&subscription).await)
	})
}

#[no_mangle]
pub extern "system" fn Java_org_opengrind_push_PushServer_nativeConfirm<
	'local,
>(
	mut env: JNIEnv<'local>,
	_class: JClass<'local>,
	to: JString<'local>,
	p256dh: JString<'local>,
	auth: JString<'local>,
	code: JString<'local>,
) -> jstring {
	let (Some(subscription), Some(code)) = (
		web_push(
			&mut env,
			JavaSubscription {
				to: &to,
				p256dh: &p256dh,
				auth: &auth,
			},
		),
		text(&mut env, &code),
	) else {
		return unreadable(&mut env, "confirm");
	};
	answer(&mut env, "confirm", async |client| {
		confirmation_reply(
			client
				.confirm(Confirm {
					subscription: &subscription,
					code: &code,
				})
				.await,
		)
	})
}

#[no_mangle]
pub extern "system" fn Java_org_opengrind_push_PushServer_nativeLookup<
	'local,
>(
	mut env: JNIEnv<'local>,
	_class: JClass<'local>,
	p256dh: JString<'local>,
	auth: JString<'local>,
) -> jstring {
	let Some(record) = record(
		&mut env,
		JavaRecord {
			p256dh: &p256dh,
			auth: &auth,
		},
	) else {
		return unreadable(&mut env, "lookup");
	};
	answer(&mut env, "lookup", async |client| {
		registration_reply(
			client
				.lookup(Lookup {
					record: &record,
					app: None,
				})
				.await,
		)
	})
}

#[no_mangle]
pub extern "system" fn Java_org_opengrind_push_PushServer_nativeUpdate<
	'local,
>(
	mut env: JNIEnv<'local>,
	_class: JClass<'local>,
	to: JString<'local>,
	p256dh: JString<'local>,
	auth: JString<'local>,
	new_to: JString<'local>,
	new_p256dh: JString<'local>,
	new_auth: JString<'local>,
) -> jstring {
	let (Some(current), Some(new)) = (
		web_push(
			&mut env,
			JavaSubscription {
				to: &to,
				p256dh: &p256dh,
				auth: &auth,
			},
		),
		web_push(
			&mut env,
			JavaSubscription {
				to: &new_to,
				p256dh: &new_p256dh,
				auth: &new_auth,
			},
		),
	) else {
		return unreadable(&mut env, "update");
	};
	answer(&mut env, "update", async |client| {
		update_reply(
			client
				.update(Update {
					current: &current,
					new: &new,
				})
				.await,
		)
	})
}

#[no_mangle]
pub extern "system" fn Java_org_opengrind_push_PushServer_nativeUnenroll<
	'local,
>(
	mut env: JNIEnv<'local>,
	_class: JClass<'local>,
	p256dh: JString<'local>,
	auth: JString<'local>,
) -> jstring {
	let Some(record) = record(
		&mut env,
		JavaRecord {
			p256dh: &p256dh,
			auth: &auth,
		},
	) else {
		return unreadable(&mut env, "unenroll");
	};
	answer(&mut env, "unenroll", async |client| {
		done_reply(client.unenroll(&record).await)
	})
}

fn client() -> Result<&'static PushClient, ConfigError> {
	static CLIENT: OnceLock<Result<PushClient, ConfigError>> = OnceLock::new();
	CLIENT
		.get_or_init(|| PushClient::new(&PUSH_SERVER))
		.as_ref()
		.map_err(|error| *error)
}

fn answer(
	env: &mut JNIEnv,
	call: &str,
	work: impl AsyncFnOnce(&'static PushClient) -> ServerReply,
) -> jstring {
	let reply = std::panic::catch_unwind(AssertUnwindSafe(|| match client() {
		Ok(client) => tauri::async_runtime::block_on(work(client)),
		Err(error) => {
			tracing::warn!(
				"[push-server] the server config is unusable: {error:?}"
			);
			ServerReply::of(ServerOutcome::Refused)
		}
	}))
	.unwrap_or_else(|_| {
		tracing::error!("[push-server] {call} panicked");
		ServerReply::of(ServerOutcome::Refused)
	});
	if reply.outcome != ServerOutcome::Done.code() {
		tracing::warn!("[push-server] {call} answered {}", reply.outcome);
	}
	java_string(env, &reply)
}

fn unreadable(env: &mut JNIEnv, call: &str) -> jstring {
	tracing::warn!("[push-server] {call} arguments unreadable");
	java_string(env, &ServerReply::of(ServerOutcome::Refused))
}

fn java_string(env: &mut JNIEnv, reply: &ServerReply) -> jstring {
	env.new_string(reply.json())
		.map_or(std::ptr::null_mut(), JString::into_raw)
}

fn text(env: &mut JNIEnv, string: &JString) -> Option<String> {
	env.get_string(string).ok().map(String::from)
}

struct JavaSubscription<'a, 'local> {
	to: &'a JString<'local>,
	p256dh: &'a JString<'local>,
	auth: &'a JString<'local>,
}

struct JavaRecord<'a, 'local> {
	p256dh: &'a JString<'local>,
	auth: &'a JString<'local>,
}

fn web_push(
	env: &mut JNIEnv,
	JavaSubscription { to, p256dh, auth }: JavaSubscription,
) -> Option<Subscription> {
	Some(Subscription {
		to: Destination::WebPush(text(env, to)?),
		p256dh: text(env, p256dh)?,
		auth: text(env, auth)?,
	})
}

fn record(
	env: &mut JNIEnv,
	JavaRecord { p256dh, auth }: JavaRecord,
) -> Option<Record> {
	Some(Record {
		p256dh: text(env, p256dh)?,
		credential: Credential::Auth(text(env, auth)?),
	})
}

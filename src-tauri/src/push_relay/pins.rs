use std::collections::BTreeSet;

use super::server::ServerOutcome;
use super::Outcome;
use crate::pin_support::{
	is_identifier, kotlin_package, manifest_element, spaced_match, squashed,
	xml_attribute, MANIFEST,
};

const RELAY_GRINDR: Bridge = Bridge {
	class: "RelayGrindr",
	kotlin: include_str!(
		"../../gen/android/app/src/main/java/org/opengrind/push/RelayGrindr.kt"
	),
	rust_file: "push_relay/android.rs",
	rust: include_str!("android.rs"),
};

const PUSH_SERVER: Bridge = Bridge {
	class: "PushServer",
	kotlin: include_str!(
		"../../gen/android/app/src/main/java/org/opengrind/push/PushServer.kt"
	),
	rust_file: "push_relay/server/android.rs",
	rust: include_str!("server/android.rs"),
};

const RELAY_REGISTRATION: &str = include_str!(
	"../../gen/android/app/src/main/java/org/opengrind/push/RelayRegistration.kt"
);

const SERVER_REPLY: &str = include_str!(
	"../../android-logic/src/main/kotlin/org/opengrind/push/relay/ServerReply.kt"
);

const PUSH_EVENT: &str = "org.unifiedpush.android.connector.PUSH_EVENT";

type Parameter<'a> = (&'a str, &'a str);

struct Bridge {
	class: &'static str,
	kotlin: &'static str,
	rust_file: &'static str,
	rust: &'static str,
}

impl Bridge {
	fn kotlin_file(&self) -> String {
		format!("{}.kt", self.class)
	}

	fn symbol_prefix(&self) -> String {
		let package = kotlin_package(self.kotlin, &self.kotlin_file());
		format!("Java_{}_{}_", package.replace('.', "_"), self.class)
	}

	fn kotlin_externals(&self) -> BTreeSet<&'static str> {
		self.kotlin
			.split("external fun ")
			.skip(1)
			.filter_map(|declaration| declaration.split('(').next())
			.map(str::trim)
			.collect()
	}

	fn rust_exports(&self) -> BTreeSet<String> {
		let marker = format!(
			"#[no_mangle]pubextern\"system\"fn{}",
			self.symbol_prefix()
		);
		squashed(self.rust)
			.split(&marker)
			.skip(1)
			.map(|rest| {
				rest.chars().take_while(|c| is_identifier(*c)).collect()
			})
			.collect()
	}
}

fn package() -> &'static str {
	kotlin_package(RELAY_GRINDR.kotlin, "RelayGrindr.kt")
}

fn jni_parameter_type(kotlin: &str) -> &'static str {
	match kotlin {
		"String" => "JString<'local>",
		other => {
			panic!(
				"the JNI pin has no JNI parameter type for the Kotlin {other}"
			)
		}
	}
}

fn jni_return_type(kotlin: &str) -> &'static str {
	match kotlin {
		"Boolean" => "jboolean",
		"Int" => "jint",
		"String" | "String?" => "jstring",
		other => {
			panic!("the JNI pin has no JNI return type for the Kotlin {other}")
		}
	}
}

fn snake_case(name: &str) -> String {
	let mut snake = String::new();
	for character in name.chars() {
		if character.is_uppercase() {
			snake.push('_');
		}
		snake.push(character.to_ascii_lowercase());
	}
	snake
}

fn parameters(list: &str) -> Vec<Parameter<'_>> {
	list.split(',')
		.map(str::trim)
		.filter(|parameter| !parameter.is_empty())
		.map(|parameter| {
			let (name, kind) = parameter.split_once(':').unwrap_or_else(|| {
				panic!("the parameter {parameter} declares no type")
			});
			(name.trim(), kind.trim())
		})
		.collect()
}

fn signature<'a>(
	source: &'a str,
	header: &str,
	returns: &str,
	end: char,
) -> (Vec<Parameter<'a>>, &'a str) {
	let found = spaced_match(source, header)
		.unwrap_or_else(|| panic!("no {header} to compare signatures with"));
	let rest = &source[found.end..];
	let open = rest
		.find('(')
		.unwrap_or_else(|| panic!("{header} has no parameter list"));
	let (list, after) = rest[open + 1..]
		.split_once(')')
		.unwrap_or_else(|| panic!("{header} has no closing parenthesis"));
	let answer = after
		.trim_start()
		.strip_prefix(returns)
		.unwrap_or_else(|| panic!("{header} declares no return type"));
	let answer = answer.split(end).next().unwrap_or_default().trim();
	(parameters(list), answer)
}

fn jni_signature<'a>(
	source: &'a str,
	header: &str,
) -> (Vec<Parameter<'a>>, &'a str) {
	let (mut parameters, answer) = signature(source, header, "->", '{');
	assert!(
		parameters.len() >= 2
			&& parameters[0].1.starts_with("JNIEnv")
			&& parameters[1].1.starts_with("JClass"),
		"{header} no longer starts with the JNIEnv and JClass every static JNI function takes"
	);
	(parameters.split_off(2), answer)
}

fn kotlin_integer(source: &str, file: &str, name: &str) -> i32 {
	let start = spaced_match(source, &format!("const val {name} ="))
		.unwrap_or_else(|| panic!("{file} no longer declares {name}"))
		.end;
	let literal: String = source[start..]
		.trim_start()
		.chars()
		.take_while(char::is_ascii_digit)
		.collect();
	literal
		.parse()
		.unwrap_or_else(|_| panic!("{file} {name} is not an integer literal"))
}

#[test]
fn a_relay_signature_is_read_as_named_typed_parameters_in_order() {
	let kotlin =
		"external fun nativeRegister(token: String,\n\tprofileId: String,\n): Int\n";
	assert_eq!(
		signature(kotlin, "external fun nativeRegister", ":", '\n'),
		(vec![("token", "String"), ("profileId", "String")], "Int")
	);
	let jni = "fn Java_x_nativeRegister<\n\t'local,\n>(\n\tmut env: JNIEnv<'local>,\n\t_class: JClass<'local>,\n\tprofile_id: JString<'local>,\n) -> jint {";
	assert_eq!(
		jni_signature(jni, "fn Java_x_nativeRegister"),
		(vec![("profile_id", "JString<'local>")], "jint")
	);
	assert_eq!(snake_case("profileId"), "profile_id");
}

#[test]
fn every_native_call_kotlin_declares_is_exported_by_the_library_it_loads() {
	for (bridge, expected) in [
		(
			&RELAY_GRINDR,
			BTreeSet::from(["nativeRegister", "nativeUnregister"]),
		),
		(
			&PUSH_SERVER,
			BTreeSet::from([
				"nativeUrl",
				"nativeAttested",
				"nativeKeys",
				"nativeCheck",
				"nativeEnroll",
				"nativeConfirm",
				"nativeLookup",
				"nativeUpdate",
				"nativeUnenroll",
			]),
		),
	] {
		let kotlin = bridge.kotlin_externals();
		assert_eq!(
			kotlin,
			expected,
			"{} declares other native calls than its pin expects",
			bridge.kotlin_file()
		);
		let exported = bridge.rust_exports();
		assert_eq!(
			exported.iter().map(String::as_str).collect::<BTreeSet<_>>(),
			kotlin,
			"{} exports other {}* symbols than {} declares, so a call would die with UnsatisfiedLinkError",
			bridge.rust_file,
			bridge.symbol_prefix(),
			bridge.kotlin_file()
		);
		assert!(
			squashed(bridge.kotlin)
				.contains("System.loadLibrary(\"open_grind_lib\")"),
			"{} no longer loads the library that defines its native calls",
			bridge.kotlin_file()
		);
	}
}

#[test]
fn every_native_call_takes_and_returns_what_kotlin_declares() {
	for bridge in [&RELAY_GRINDR, &PUSH_SERVER] {
		for method in bridge.kotlin_externals() {
			let (parameters, answer) = signature(
				bridge.kotlin,
				&format!("external fun {method}"),
				":",
				'\n',
			);
			let symbol = format!("{}{method}", bridge.symbol_prefix());
			let (jni_parameters, jni_answer) =
				jni_signature(bridge.rust, &format!("fn {symbol}"));
			assert_eq!(
				jni_parameters
					.iter()
					.map(|(name, kind)| ((*name).to_owned(), *kind))
					.collect::<Vec<_>>(),
				parameters
					.iter()
					.map(|(name, kind)| {
						(snake_case(name), jni_parameter_type(kind))
					})
					.collect::<Vec<_>>(),
				"{} {symbol} reads different parameters, or the same ones in another order, than {} passes, so it would link and read garbage",
				bridge.rust_file,
				bridge.kotlin_file()
			);
			assert_eq!(
				jni_answer,
				jni_return_type(answer),
				"{} {symbol} returns something other than the {answer} {} expects",
				bridge.rust_file,
				bridge.kotlin_file()
			);
		}
	}
}

#[test]
fn the_relay_registration_reads_the_result_codes_rust_returns() {
	for (constant, outcome) in [
		("ACCEPTED", Outcome::Done),
		("RETRYABLE", Outcome::Retry),
		("ACCOUNT_CHANGED", Outcome::Refused),
	] {
		assert_eq!(
			kotlin_integer(RELAY_REGISTRATION, "RelayRegistration.kt", constant),
			outcome.code(),
			"RelayRegistration.kt {constant} is not the code push_relay returns for {outcome:?}"
		);
	}
}

#[test]
fn the_server_reply_reads_the_outcome_codes_rust_returns() {
	for (constant, outcome) in [
		("DONE", ServerOutcome::Done),
		("RETRY", ServerOutcome::Retry),
		("UNVERIFIED", ServerOutcome::Unverified),
		("GONE", ServerOutcome::Gone),
		("CREDENTIAL_REJECTED", ServerOutcome::CredentialRejected),
		("DESTINATION_REJECTED", ServerOutcome::DestinationRejected),
		("DESTINATION_FULL", ServerOutcome::DestinationFull),
		("EXISTS", ServerOutcome::Exists),
		("REFUSED", ServerOutcome::Refused),
		("KEYS_CHANGED", ServerOutcome::KeysChanged),
		("OUTDATED", ServerOutcome::Outdated),
	] {
		assert_eq!(
			kotlin_integer(SERVER_REPLY, "ServerReply.kt", constant),
			outcome.code(),
			"ServerReply.kt {constant} is not the code push_relay/server returns for {outcome:?}"
		);
	}
}

#[test]
fn the_relay_services_are_declared_where_android_and_the_connector_find_them() {
	let package = package();
	let jobs =
		manifest_element("service", &format!("{package}.RelayJobService"));
	assert_eq!(
		xml_attribute(jobs, "android:permission"),
		Some("android.permission.BIND_JOB_SERVICE"),
		"a JobService Android cannot bind never registers the relay token"
	);
	assert_eq!(
		xml_attribute(jobs, "android:exported"),
		Some("false"),
		"RelayJobService must not be reachable from other apps"
	);

	let pushes =
		manifest_element("service", &format!("{package}.RelayPushService"));
	assert_eq!(
		xml_attribute(pushes, "android:exported"),
		Some("false"),
		"RelayPushService must not be reachable from other apps"
	);
	assert!(
		!pushes.ends_with('/'),
		"RelayPushService declares no intent filter"
	);
	let declared = MANIFEST
		.find(pushes)
		.map(|start| &MANIFEST[start..])
		.expect("the RelayPushService element is part of the manifest");
	let declared = declared
		.split_once("</service>")
		.map_or(declared, |(inside, _)| inside);
	assert!(
		squashed(declared)
			.contains(&format!("<actionandroid:name=\"{PUSH_EVENT}\"/>")),
		"RelayPushService does not filter {PUSH_EVENT}, so the connector never delivers an endpoint or a message"
	);
}

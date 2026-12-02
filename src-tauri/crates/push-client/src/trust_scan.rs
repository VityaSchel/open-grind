use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

const THIS_FILE: &str = "src-tauri/crates/push-client/src/trust_scan.rs";
const SMALLEST_TREE: usize = 1000;

const RUST: &[&str] = &[
	"set_custom_verify_callback",
	"set_cert_verify_callback",
	"set_verify_callback",
	"set_verify(",
	"SslVerifyMode",
	"verify_hostname",
	"param_mut",
	"cert_store",
	"CertStore",
	"X509StoreBuilder",
	"add_cert",
	"add_der_cert",
	"add_pem_cert",
	"add_stack_pem_cert",
	"add_file_pem_cert",
	"set_ca_file",
	"load_verify_locations",
	"set_default_verify_paths",
	"no_default_verify_builder",
	"set_ssl_callback",
	"cert_verification",
	"danger_accept",
	"dangerous()",
	"ServerCertVerifier",
	"add_root_certificate",
	"RootCertStore",
	"tls_built_in_root_certs",
	"TLS_SERVER_ROOT_CERTS",
	"X509::from_der",
	"X509::from_pem",
	"stack_from_pem",
	"tls_errors_policy",
	"TLSErrorsPolicy",
	"allow_tls_certificate_for_host",
	"ServerCertificateError",
	"SecTrust",
	"SecCertificateCreate",
	"URLAuthenticationChallenge",
	"ReceiveAuthenticationChallenge",
	"URLCredential",
	"X509TrustManager",
	"HostnameVerifier",
	"installCaCert",
];
const FFI: &[&str] = &[
	"SSL_CTX_set_custom_verify",
	"SSL_set_custom_verify",
	"SSL_CTX_set_verify",
	"SSL_set_verify",
	"SSL_CTX_set_cert_verify_callback",
	"SSL_VERIFY_NONE",
	"SSL_CTX_set_cert_store",
	"SSL_CTX_load_verify_locations",
	"X509_STORE_add_cert",
	"X509_STORE_set_verify",
	"tls_errors_policy",
	"TLS_ERRORS_POLICY",
	"allow_tls_certificate",
];
const KOTLIN: &[&str] = &[
	"TrustManager",
	"HostnameVerifier",
	"SSLContext",
	"SSLSocketFactory",
	"sslSocketFactory",
	"CertificateSocketFactory",
	"SSLParameters",
	"onReceivedSslError",
	"SslErrorHandler",
	"CertificateFactory",
	"setCertificateEntry",
	"AndroidCAStore",
	"createInstallIntent",
	"installCaCert",
	"nterpriseRootsEnabled",
	"NetworkSecurityPolicy",
];
const APPLE: &[&str] = &[
	"SecTrust",
	"serverTrust",
	"SecCertificateCreate",
	"URLAuthenticationChallenge",
	"ReceiveAuthenticationChallenge",
	"didReceive challenge",
	"URLCredential",
	"sec_protocol_options_set_verify_block",
];
const XML: &[&str] = &[
	"trust-anchors",
	"<certificates",
	"overridePins",
	"debug-overrides",
	"network-security-config",
	"networkSecurityConfig",
	"NSAppTransportSecurity",
	"NSAllowsArbitraryLoads",
	"NSExceptionAllowsInsecureHTTPLoads",
];

struct Known {
	path: &'static str,
	why: &'static str,
	needles: &'static [(&'static str, usize)],
}

const KNOWN: &[Known] = &[
	Known {
		path: "src-tauri/crates/push-client/src/transport/bounded.rs",
		why: "the bounded verifier itself",
		needles: &[("set_custom_verify_callback", 1), ("SslVerifyMode", 2)],
	},
	Known {
		path: "src-tauri/crates/push-client/src/config.rs",
		why: "e2e-root: the extra root of custom servers in debug e2e builds",
		needles: &[("X509::from_der", 1), ("X509::from_pem", 1)],
	},
	Known {
		path: "src-tauri/crates/push-client/src/transport/web_pki.rs",
		why: "WebPKI verification of custom servers",
		needles: &[
			("SslVerifyMode", 2),
			("TLS_SERVER_ROOT_CERTS", 1),
			("X509::from_der", 1),
			("X509StoreBuilder", 2),
			("add_cert", 1),
			("cert_store", 1),
			("set_verify(", 1),
			("verify_hostname", 1),
		],
	},
	Known {
		path: "src-tauri/crates/push-client/src/attestation/chain.rs",
		why: "the attestation token's own chain to the pinned Google root",
		needles: &[
			("X509::from_der", 1),
			("X509StoreBuilder", 2),
			("add_cert", 1),
			("param_mut", 1),
		],
	},
	Known {
		path: "src-tauri/crates/push-client/src/test_support.rs",
		why: "parses the certificate fixture",
		needles: &[("X509::from_der", 1)],
	},
];

fn needles(path: &str) -> Vec<&'static str> {
	let lists: &[&[&str]] = match Path::new(path)
		.extension()
		.and_then(|extension| extension.to_str())
	{
		Some("rs") => &[RUST, FFI],
		Some("kt" | "kts" | "java" | "gradle") => &[KOTLIN],
		Some("swift" | "m" | "mm" | "h" | "c" | "cc" | "cpp" | "hpp") => {
			&[APPLE, FFI]
		}
		Some("xml" | "plist") => &[XML],
		Some("patch" | "diff") => &[RUST, FFI, KOTLIN, APPLE, XML],
		_ => &[],
	};
	lists.concat()
}

fn findings(path: &str, source: &str) -> BTreeMap<&'static str, usize> {
	needles(path)
		.into_iter()
		.map(|needle| (needle, source.matches(needle).count()))
		.filter(|(_, count)| *count > 0)
		.collect()
}

fn repository() -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../../..")
		.canonicalize()
		.unwrap()
}

fn tracked_files() -> Vec<String> {
	let listed = Command::new("git")
		.arg("-C")
		.arg(repository())
		.args(["-c", "safe.directory=*", "ls-files", "-z"])
		.env_remove("GIT_DIR")
		.env_remove("GIT_WORK_TREE")
		.env_remove("GIT_INDEX_FILE")
		.env_remove("GIT_COMMON_DIR")
		.output()
		.expect("git is needed to list the tracked files");
	assert!(
		listed.status.success(),
		"{}",
		String::from_utf8_lossy(&listed.stderr)
	);
	String::from_utf8(listed.stdout)
		.unwrap()
		.split('\0')
		.filter(|path| !path.is_empty())
		.map(str::to_owned)
		.collect()
}

fn is_scanned(path: &str) -> bool {
	path != THIS_FILE && !needles(path).is_empty()
}

fn read(path: &str) -> String {
	let source = std::fs::read(repository().join(path))
		.unwrap_or_else(|error| panic!("{path} is unreadable: {error}"));
	String::from_utf8_lossy(&source).into_owned()
}

fn scanned_sources() -> Vec<(String, String)> {
	tracked_files()
		.into_iter()
		.filter(|path| is_scanned(path))
		.map(|path| {
			let source = read(&path);
			(path, source)
		})
		.collect()
}

#[test]
fn nothing_outside_the_known_places_touches_certificate_trust() {
	let found: BTreeMap<String, BTreeMap<&str, usize>> = scanned_sources()
		.into_iter()
		.map(|(path, source)| {
			let found = findings(&path, &source);
			(path, found)
		})
		.filter(|(_, found)| !found.is_empty())
		.collect();
	let known: BTreeMap<String, BTreeMap<&str, usize>> = KNOWN
		.iter()
		.map(|known| {
			(
				known.path.to_owned(),
				known.needles.iter().copied().collect(),
			)
		})
		.collect();
	for (path, found) in &found {
		let why = KNOWN
			.iter()
			.find(|known| known.path == path)
			.map_or("nothing is allowed here", |known| known.why);
		assert_eq!(Some(found), known.get(path), "{path}: {why}");
	}
	assert_eq!(found, known);
}

#[test]
#[should_panic(expected = "src-tauri/missing.rs is unreadable")]
fn an_unreadable_file_fails_the_scan() {
	read("src-tauri/missing.rs");
}

#[test]
fn the_file_left_out_of_the_scan_is_compiled_only_into_tests() {
	let source = include_str!("lib.rs");
	assert_eq!(source.matches("trust_scan").count(), 1);
	assert!(source.contains("#[cfg(test)]\nmod trust_scan;"));
}

#[test]
fn only_the_official_arm_reaches_the_bounded_verifier() {
	let sources = scanned_sources();
	let callers = |call: &str| -> Vec<(String, usize)> {
		sources
			.iter()
			.map(|(path, source)| (path.clone(), source.matches(call).count()))
			.filter(|(_, count)| *count > 0)
			.collect()
	};
	let within =
		|path: &str| format!("src-tauri/crates/push-client/src/{path}");
	assert_eq!(callers("bounded::"), [(within("transport.rs"), 1)]);
	assert_eq!(
		callers("connect_attested("),
		[
			(within("client.rs"), 1),
			(within("transport.rs"), 1),
			(within("transport/tests.rs"), 3),
		]
	);
	let source = include_str!("client.rs");
	let official = source.split("Trust::Official(_) => {").nth(1).unwrap();
	let arm = official.split('}').next().unwrap();
	assert!(arm.contains("connect_attested("));
}

#[test]
fn the_scan_reads_the_whole_repository() {
	let sources = scanned_sources();
	let read = |extension: &str| {
		sources
			.iter()
			.filter(|(path, _)| path.ends_with(extension))
			.count()
	};
	assert!(tracked_files().len() > SMALLEST_TREE);
	assert!(read(".rs") > 200);
	assert!(read(".kt") > 80);
	assert!(read(".swift") >= 1);
	assert!(read(".mm") >= 1);
	assert!(read(".c") >= 1);
	assert!(read("AndroidManifest.xml") >= 1);
	assert!(read("Info.plist") >= 1);
	assert!(read("tests.rs") >= 10);
	let patches = sources
		.iter()
		.filter(|(path, _)| path.starts_with("src-tauri/patches/"))
		.count();
	assert!(patches >= 9);
	assert!(sources.iter().all(|(_, source)| !source.is_empty()));
}

#[test]
fn every_kind_of_override_is_found_in_its_language() {
	for (path, source) in [
		("a.rs", "ctx.set_custom_verify_callback(mode, |_| Ok(()))"),
		("a.rs", "ctx.set_verify_callback(mode, |_, _| true)"),
		("a.rs", "ctx.set_verify(SslVerifyMode::NONE)"),
		("a.rs", "configuration.verify_hostname(false)"),
		("a.rs", "ssl.param_mut().set_flags(flags)"),
		("a.rs", "wreq::Client::builder().cert_verification(false)"),
		("a.rs", "wreq::Client::builder().cert_store(store)"),
		("a.rs", "CertStore::builder().add_pem_certs(certs)"),
		("a.rs", "builder.danger_accept_invalid_certs(true)"),
		("a.rs", "impl ServerCertVerifier for Anything {}"),
		("a.rs", "store.add_cert(root)"),
		("a.rs", "X509::from_pem(ROOT)"),
		(
			"a.rs",
			"context.set_tls_errors_policy(TLSErrorsPolicy::Ignore)",
		),
		("a.rs", "view.add_ServerCertificateErrorDetected(handler)"),
		("a.rs", "SecTrustSetAnchorCertificates(trust, anchors)"),
		("a.rs", "ffi::SSL_CTX_set_custom_verify(ctx, 0, None)"),
		("a.rs", "ffi::SSL_set_custom_verify(ssl, 0, None)"),
		("a.rs", "ffi::SSL_CTX_set_verify(ctx, mode, None)"),
		("a.rs", "ffi::SSL_set_verify(ssl, mode, None)"),
		("a.rs", "let mode = ffi::SSL_VERIFY_NONE;"),
		("a.c", "SSL_set_custom_verify(ssl, SSL_VERIFY_NONE, NULL);"),
		("a.c", "webkit_set_tls_errors_policy(manager, policy);"),
		("a.h", "#define MODE SSL_VERIFY_NONE"),
		("a.kt", "object : X509TrustManager {"),
		("a.kt", "HostnameVerifier { _, _ -> true }"),
		("a.kt", "connection.sslSocketFactory = factory"),
		("a.kt", "override fun onReceivedSslError(view: WebView) {"),
		("a.kt", "settings.enterpriseRootsEnabled(true)"),
		("a.kt", "KeyChain.createInstallIntent()"),
		("a.java", "SSLContext.getInstance(\"TLS\")"),
		("a.kts", "trust(TrustManagerFactory.getDefaultAlgorithm())"),
		("a.swift", "SecTrustSetAnchorCertificates(trust, [root])"),
		("a.swift", "URLCredential(trust: serverTrust)"),
		("a.mm", "didReceiveAuthenticationChallenge:(id)challenge"),
		("a.xml", "<trust-anchors><certificates src=\"user\"/>"),
		("a.xml", "android:networkSecurityConfig=\"@xml/config\""),
		("a.plist", "<key>NSAllowsArbitraryLoads</key>"),
		("a.gradle", "TrustManager[] trusting = []"),
		("a.patch", "+ctx.set_verify_callback(mode, |_, _| true);"),
		(
			"a.patch",
			"+    override fun onReceivedSslError(view: WebView) {",
		),
		(
			"a.patch",
			"+didReceiveAuthenticationChallenge:(id)challenge",
		),
		("a.patch", "+android:networkSecurityConfig=\"@xml/config\""),
		("a.patch", "+ffi::SSL_CTX_set_custom_verify(ctx, 0, None)"),
	] {
		assert!(!findings(path, source).is_empty(), "{path}: {source}");
	}
	assert!(findings("a.md", "store.add_cert(root)").is_empty());
}

#[test]
fn only_this_file_is_left_out_of_the_scan() {
	for path in [
		"src-tauri/src/lib.rs",
		"src-tauri/src/tests.rs",
		"src-tauri/tests/a.rs",
		"src-tauri/target/debug/a.rs",
		"src-tauri/vendor/a/b.kt",
		"src-tauri/patches/wry@0.55.1.patch",
		"src-tauri/gen/apple/Sources/open-grind/main.mm",
	] {
		assert!(is_scanned(path), "{path}");
	}
	assert!(!is_scanned(THIS_FILE));
	assert!(tracked_files().contains(&THIS_FILE.to_owned()));
}

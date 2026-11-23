use boring2::nid::Nid;
use boring2::x509::extension::{BasicConstraints, ExtendedKeyUsage, KeyUsage};
use boring2::x509::{X509Builder, X509Extension};

use super::{check, Refusal};
use crate::test_support::{
	ca_false, digital_signature, ec_key, go_certificate, localhost_only, names,
	now, server_auth, ProfileExtension, ServerLeaf, DAY, GO_BOOT, GO_HOST,
};

const HOST: &str = "localhost";

type MakeExtension = fn() -> X509Extension;

fn checked(leaf: ServerLeaf) -> Result<(), Refusal> {
	check(&[&leaf.issue(&ec_key())], HOST, now())
}

fn with(replaced: X509Extension, at: ProfileExtension) -> Result<(), Refusal> {
	checked(ServerLeaf::replacing(replaced, at))
}

fn extension(nid: Nid, value: &str) -> X509Extension {
	let builder = X509Builder::new().unwrap();
	let context = builder.x509v3_context(None, None);
	X509Extension::new_nid(None, Some(&context), nid, value).unwrap()
}

#[test]
fn a_profile_certificate_is_accepted() {
	assert_eq!(checked(ServerLeaf::default()), Ok(()));
}

#[test]
fn the_profile_certificate_go_makes_is_accepted_for_its_host_and_window_only() {
	let certificate = go_certificate();
	let at = |host: &str, now: i64| check(&[&certificate], host, now);
	assert_eq!(at(GO_HOST, GO_BOOT), Ok(()));
	assert_eq!(at(HOST, GO_BOOT), Err(Refusal::SubjectAltName));
	let starts = GO_BOOT - 3600;
	let ends = starts + 14 * DAY;
	assert_eq!(at(GO_HOST, starts), Ok(()));
	assert_eq!(at(GO_HOST, ends), Ok(()));
	assert_eq!(at(GO_HOST, starts - 1), Err(Refusal::NotYetValid));
	assert_eq!(at(GO_HOST, ends + 1), Err(Refusal::Expired));
}

#[test]
fn anything_but_exactly_one_certificate_is_refused() {
	let leaf = ServerLeaf::default().issue(&ec_key());
	let other = ServerLeaf::default().issue(&ec_key());
	assert_eq!(check(&[], HOST, now()), Err(Refusal::ChainLength));
	assert_eq!(
		check(&[&leaf, &other], HOST, now()),
		Err(Refusal::ChainLength)
	);
	assert_eq!(
		check(&[&leaf, &leaf], HOST, now()),
		Err(Refusal::ChainLength)
	);
}

#[test]
fn a_certificate_outside_its_window_is_refused() {
	assert_eq!(
		checked(ServerLeaf {
			valid: (now() - 15 * DAY, now() - 60),
			..ServerLeaf::default()
		}),
		Err(Refusal::Expired)
	);
	assert_eq!(
		checked(ServerLeaf {
			valid: (now() + 60, now() + 14 * DAY),
			..ServerLeaf::default()
		}),
		Err(Refusal::NotYetValid)
	);
}

#[test]
fn a_certificate_signed_by_another_key_is_refused() {
	assert_eq!(
		checked(ServerLeaf {
			signer: Some(ec_key()),
			..ServerLeaf::default()
		}),
		Err(Refusal::SelfSignature)
	);
}

#[test]
fn a_certificate_authority_is_refused() {
	let authorities = [
		BasicConstraints::new().critical().ca().build().unwrap(),
		BasicConstraints::new().ca().pathlen(0).build().unwrap(),
	];
	for authority in authorities {
		assert_eq!(
			with(authority, ProfileExtension::BasicConstraints),
			Err(Refusal::BasicConstraints)
		);
	}
	assert_eq!(
		checked(ServerLeaf::without(ProfileExtension::BasicConstraints)),
		Err(Refusal::BasicConstraints)
	);
}

#[test]
fn any_key_usage_but_digital_signature_alone_is_refused() {
	let usages: [fn(&mut KeyUsage); 9] = [
		|usage| {
			usage.digital_signature().key_cert_sign();
		},
		|usage| {
			usage.key_cert_sign();
		},
		|usage| {
			usage.digital_signature().crl_sign();
		},
		|usage| {
			usage.digital_signature().non_repudiation();
		},
		|usage| {
			usage.digital_signature().key_encipherment();
		},
		|usage| {
			usage.digital_signature().data_encipherment();
		},
		|usage| {
			usage.digital_signature().key_agreement();
		},
		|usage| {
			usage.digital_signature().key_agreement().encipher_only();
		},
		|usage| {
			usage.digital_signature().key_agreement().decipher_only();
		},
	];
	for set in usages {
		let mut usage = KeyUsage::new();
		set(usage.critical());
		assert_eq!(
			with(usage.build().unwrap(), ProfileExtension::KeyUsage),
			Err(Refusal::KeyUsage)
		);
	}
	assert_eq!(
		checked(ServerLeaf::without(ProfileExtension::KeyUsage)),
		Err(Refusal::KeyUsage)
	);
}

#[test]
fn any_extended_key_usage_but_server_auth_alone_is_refused() {
	let usages: [fn(&mut ExtendedKeyUsage); 4] = [
		|usage| {
			usage.client_auth();
		},
		|usage| {
			usage.server_auth().client_auth();
		},
		|usage| {
			usage.server_auth().code_signing();
		},
		|usage| {
			usage.server_auth().other("2.5.29.37.0");
		},
	];
	for set in usages {
		let mut usage = ExtendedKeyUsage::new();
		set(&mut usage);
		assert_eq!(
			with(usage.build().unwrap(), ProfileExtension::ExtendedKeyUsage),
			Err(Refusal::ExtendedKeyUsage)
		);
	}
	assert_eq!(
		checked(ServerLeaf::without(ProfileExtension::ExtendedKeyUsage)),
		Err(Refusal::ExtendedKeyUsage)
	);
}

#[test]
fn any_name_but_the_host_is_refused() {
	for name in [
		"push.opengrind.org",
		"*.localhost",
		"*",
		"LOCALHOST",
		"localhost.",
		"localhost.example",
		"www.localhost",
	] {
		let named = names(|names| {
			names.dns(name);
		});
		assert_eq!(
			with(named, ProfileExtension::SubjectAltName),
			Err(Refusal::SubjectAltName),
			"{name}"
		);
	}
	assert_eq!(
		checked(ServerLeaf::without(ProfileExtension::SubjectAltName)),
		Err(Refusal::SubjectAltName)
	);
}

#[test]
fn any_name_beside_the_host_is_refused() {
	let additions = [
		names(|names| {
			names.dns("localhost").dns("example.org");
		}),
		names(|names| {
			names.dns("localhost").dns("localhost");
		}),
		names(|names| {
			names.dns("localhost").dns("*.localhost");
		}),
		names(|names| {
			names.dns("localhost").ip("127.0.0.1");
		}),
		names(|names| {
			names.ip("127.0.0.1").dns("localhost");
		}),
		names(|names| {
			names.dns("localhost").uri("https://localhost");
		}),
		names(|names| {
			names.dns("localhost").email("push@localhost");
		}),
		names(|names| {
			names.dns("localhost").rid("1.2.3.4");
		}),
		extension(
			Nid::SUBJECT_ALT_NAME,
			"DER:301b82096c6f63616c686f7374a40e300c310a300806035504030c0161",
		),
		extension(
			Nid::SUBJECT_ALT_NAME,
			"DER:301882096c6f63616c686f7374a00b06032a0304a0040c026869",
		),
	];
	for addition in additions {
		assert_eq!(
			with(addition, ProfileExtension::SubjectAltName),
			Err(Refusal::SubjectAltName)
		);
	}
}

#[test]
fn the_host_as_another_kind_of_name_is_refused() {
	let others = [
		names(|names| {
			names.uri("localhost");
		}),
		names(|names| {
			names.email("localhost");
		}),
	];
	for other in others {
		assert_eq!(
			with(other, ProfileExtension::SubjectAltName),
			Err(Refusal::SubjectAltName)
		);
	}
	let address = names(|names| {
		names.ip("127.0.0.1");
	});
	let leaf = ServerLeaf::replacing(address, ProfileExtension::SubjectAltName);
	assert_eq!(
		check(&[&leaf.issue(&ec_key())], "127.0.0.1", now()),
		Err(Refusal::SubjectAltName)
	);
}

#[test]
fn a_name_list_with_trailing_bytes_is_refused() {
	let encoded = |value: &str| {
		with(
			extension(Nid::SUBJECT_ALT_NAME, value),
			ProfileExtension::SubjectAltName,
		)
	};
	assert_eq!(encoded("DER:300b82096c6f63616c686f7374"), Ok(()));
	assert_eq!(
		encoded("DER:300b82096c6f63616c686f73740500"),
		Err(Refusal::SubjectAltName)
	);
}

#[test]
fn any_extension_outside_the_profile_is_refused() {
	let extras = [
		extension(Nid::NAME_CONSTRAINTS, "permitted;DNS:localhost"),
		extension(Nid::NETSCAPE_COMMENT, "comment"),
		extension(Nid::SUBJECT_KEY_IDENTIFIER, "0102030405"),
		localhost_only(),
	];
	for extra in extras {
		assert_eq!(
			checked(ServerLeaf::adding(extra)),
			Err(Refusal::UnknownExtension)
		);
	}
}

fn adding_last(extension: X509Extension) -> Result<(), Refusal> {
	checked(ServerLeaf::adding(extension))
}

fn adding_first(extension: X509Extension) -> Result<(), Refusal> {
	let mut leaf = ServerLeaf::default();
	leaf.extensions.insert(0, extension);
	checked(leaf)
}

fn certificate_signing() -> X509Extension {
	KeyUsage::new()
		.critical()
		.digital_signature()
		.key_cert_sign()
		.build()
		.unwrap()
}

fn client_auth() -> X509Extension {
	ExtendedKeyUsage::new().client_auth().build().unwrap()
}

fn authority() -> X509Extension {
	BasicConstraints::new().critical().ca().build().unwrap()
}

fn other_host() -> X509Extension {
	names(|names| {
		names.dns("push.opengrind.org");
	})
}

#[test]
fn an_agreeing_duplicate_extension_is_refused() {
	let duplicates: [MakeExtension; 4] =
		[digital_signature, server_auth, ca_false, localhost_only];
	for duplicate in duplicates {
		assert_eq!(adding_first(duplicate()), Err(Refusal::UnknownExtension));
		assert_eq!(adding_last(duplicate()), Err(Refusal::UnknownExtension));
	}
}

#[test]
fn a_conflicting_duplicate_extension_is_refused_in_either_order() {
	let conflicts: [(MakeExtension, Refusal); 4] = [
		(certificate_signing, Refusal::KeyUsage),
		(client_auth, Refusal::ExtendedKeyUsage),
		(authority, Refusal::BasicConstraints),
		(other_host, Refusal::SubjectAltName),
	];
	for (conflicting, refusal) in conflicts {
		assert_eq!(adding_first(conflicting()), Err(refusal));
		assert_eq!(adding_last(conflicting()), Err(Refusal::UnknownExtension));
	}
}

#[test]
fn a_certificate_without_extensions_is_refused() {
	assert!(checked(ServerLeaf {
		extensions: Vec::new(),
		..ServerLeaf::default()
	})
	.is_err());
}

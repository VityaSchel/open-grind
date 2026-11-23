use boring2::nid::Nid;
use boring2::x509::extension::{BasicConstraints, ExtendedKeyUsage, KeyUsage};
use boring2::x509::{X509Builder, X509Extension, X509};

use super::{check, Refusal};
use crate::test_support::{
	ec_key, localhost_only, names, now, ProfileExtension, ServerLeaf, DAY,
};

const HOST: &str = "localhost";
const GO_HOST: &str = "push.opengrind.org";
const GO_BOOT: i64 = 1_795_521_600;
const GO_CERTIFICATE: &str = concat!(
	"3082017c30820123a003020102020101300a06082a8648ce3d040302301d311b30190603",
	"5504031312707573682e6f70656e6772696e642e6f7267301e170d323631313234313130",
	"3030305a170d3236313230383131303030305a301d311b30190603550403131270757368",
	"2e6f70656e6772696e642e6f72673059301306072a8648ce3d020106082a8648ce3d0301",
	"07034200",
	"04fec66f519673f6c7afc3ee05afe44d9a2f4735b003e8aeb5e668283e4742f29324f200",
	"1365fc7ee833651d5401de9dbfaf7fa309044023a0a25768cb948ca01ea3543052300e06",
	"03551d0f0101ff04040302078030130603551d25040c300a06082b06010505070301300c",
	"0603551d130101ff04023000301d0603551d11041630148212707573682e6f70656e6772",
	"696e642e6f7267300a06082a8648ce3d0403020347003044022016d4ea46009e6b7539fc",
	"429ffadbba2aec47dcd757d39e50ab1ad93b019339b7022022abb1b639b2ed4fc7ee46f7",
	"501d5f92a0dac7acbf67cfa5721eb5b8289bd4be",
);

fn go_certificate() -> X509 {
	let der: Vec<u8> = (0..GO_CERTIFICATE.len())
		.step_by(2)
		.map(|at| u8::from_str_radix(&GO_CERTIFICATE[at..at + 2], 16).unwrap())
		.collect();
	X509::from_der(&der).unwrap()
}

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

#[test]
fn a_certificate_without_extensions_is_refused() {
	assert!(checked(ServerLeaf {
		extensions: Vec::new(),
		..ServerLeaf::default()
	})
	.is_err());
}

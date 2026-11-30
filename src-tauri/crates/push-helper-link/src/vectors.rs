use relay_protocol::{Credential, Enrollment};

use crate::answer::{
	read_answer, Answer, AnswerMessage, Broken, BrokenCause, EnrollmentState,
	Paired,
};
use crate::json::canonical;
use crate::key::PairingKey;
use crate::link::SealedLink;
use crate::outbound::{
	sealed_forget, sealed_pair, sealed_renew, sealed_template,
};
use crate::seal::{Nonce, NONCE_SIZE};
use crate::server::HelperServer;
use crate::template::NotificationTemplate;
use crate::test_support::{
	account, answer_link, custom_server, key, relay_key, APP_KEY, FCM_TOKEN,
	P256DH,
};

const VECTOR_TEMPLATE: &str = r#"{"drop":[{"present":"_ab"}],"grindrKeys":{"SOMEONE_TITLE":"someone"},"kinds":{},"lang":"de","rev":7,"rules":[{"do":"drop"}],"strings":{"fallback":"Neue Mitteilung\u000a\u0009\"zitiert\" \\ / é 🙂 \u001f","someone":"Jemand"},"v":1}"#;

const PAIR_OFFICIAL: &str =
	"opengrind-notifications://pair?v=1&k=AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8&m=AQEBAQEBAQEBAQEBDOGEVgvqHQigdl06WSYXm4oZ3p3T5HWVsIpooNlIzn7ooUBjxPh4CWkO1axX1_gV-cdyLyGZ53CeH0VS5Q6pq28CMNTkUaxP30ZiMlqEVZTG-vuyF704Vogur5vDAA_88-hCzYKA9tqSlpCyBmlMYBRq8NuHHSI3rTKljSRcZxjHzqYIUHw20pYWhLRWglz77Ovm67Ph09KieVElth2DK2Nk9ief4yeHTHexDgaIBTBbgT9ZDN_1w9wL_7bi_ugjWVNjwXJtEs1r6xi6vBe20m2UofXCab9-YmBbvbSy_V9awdogIg1nUjihYXXaf2dalUZzt1RhMIIbMLnAQfSoREmtNN-bPI4EjZZ0pZgVTUwYDkJTkejdwk1IyMGj7KAHim58Z3FObds0K-tFhfGWbgquJCq1YUFJqXAurODLGf6H-3w";
const PAIR_CUSTOM: &str =
	"opengrind-notifications://pair?v=1&k=AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8&m=AgICAgICAgICAgIC4Ap42Nq2RDW_p5jacjifUF2e_irWMxu4AQ--TzMqeY2Uj_pOPVjR4uhGoMKPijj9APs25mTbvQhtqwHXZDtUduz3ZV1ZTzuliNw_8nlfM4LOh-yOlPTbhQCJwpmQvB7Nd6dv4RwBFzmbmWLtykg1gzsZpLQkE2neq93WEWHMO8cBMEvl3ol33WxU0tAidNLCOi44FQ4ZqEHtr_TiOmgDpTQxKYhZR-BJAnJ2g1SWDzgzwb_bbknSC8-GiM2Noz0eXgtfqGj_n3ofXQIBzoX2ZM7ouA4s5SqPXkJKFu9ACYXyYstqlbDHguKtXqDDUmkPhrqevlSOgm64L37bvyetflNQOh1OpJkEk7U0IW6D267UCfCAOSb9s48JtGv1K-cGvjU-4zbc4GDTeoNEFLqw4GyszwN6BEAOEXJjtAcgRjoeOyIUJINKm4TyZB5bYWvj4zijJogQk83V38fZ";
const RENEW: &str =
	"opengrind-notifications://renew?v=1&m=AwMDAwMDAwMDAwMDlWldtWj9J3iqfzxcjOsRRFshp7aYn1_4wewpUUBjmR3fdB7yh-lV33rWn-IiERhcxTZHkr-xqaBi8w";
const FORGET: &str =
	"opengrind-notifications://forget?v=1&m=BAQEBAQEBAQEBAQEH6Wv60o65PO-dnlRft_gQdEaTBMjzyWKdGZ_8WJYL8qNOmIWcW9VCc3DES8AJWfI93bEnNAhwWWU8uPdcw";
const TEMPLATE: &str =
	"opengrind-notifications://template?v=1&m=BQUFBQUFBQUFBQUFNxS5EsNS74RLrDHCSFJDlhQAxZmmvfbCcXC9b5p-IBJrNHctaLgCNkhkEkYpof5E3YrdRl29QMKoR__3dYDiiWBqQUmVWqXL9W3fhQksRyUNakjeGFbkCixtdBoDPkeSZxZ3IGx2odhTP94K7oYcyhE_smngfTUJtrse2ZlDtLRen0oM8QlZgtIgA6LzEsjnYOaL4D_w5nHxqrFpbQOejUA-U7NFvlONLCkrhhwHrpXYY--vtzZ0vS0iTXkzbKOkjW9WF-igKFvUU4NjW8AT0woe9iWfh1EC2HA0OppwL5S70eONaLinemu4ZalumiGqQaQpSBOsIXZN_UG7LUrVbCcB_joJ-OUxpmShGsdFtqIlbi7CbmiLH-2kM4TY7TgLCfWIlcMcGJTSV01Vl-Xn";
const PAIRED_READY: &str =
	"opengrind://push-helper?v=1&m=BgYGBgYGBgYGBgYGR3qM6hra2P-vRr-cBiKcfkrzORcHDueI9a75tkfrUwngg4aFZMv_VlrISFtT3PMQzEmsgwxzzJt6gnrxoDqcICuDzdbOzdqH7aACjyj5R5JcBD7wRmUz1EgDNFsC29yqhznfGrEIMewbVLZqPu-2FsTbNcNqw28nTVCxJ1TZq3obXDrwo6L0uRhapRahGcCSnS9MJYqaei04WDobo1-Uj2JtUh5yfHdnOzuqrw-5O9Q_DtnhgHVcdYgcwccc3Dw6JUxrhKvGPF5x-4U3CkOC5uc8_X_9YpWlK1ayM3wGyHEKoAJYCQcya6rfqxMgha_yBuOJlLjgjKWpy_X_EgUu2JXOnK4XzP-_ySMtBnvDBV5MQptVcGcLwRb0q9JNtWMbdtB7gWDj0YbYeyIKk9rl-7t04ZuhNLOWnlHtEpGYxTO6nwgK4tecBkoNNTzSbcPphpgLJSiP_Hszd0x-qkDXY4mfzt6THFcszfSqmGbHZhQWbrUF9rnwp6XhqPiZuWvROhKKN-hOqQs";
const PAIRED_REGISTERING: &str =
	"opengrind://push-helper?v=1&m=BwcHBwcHBwcHBwcHdEjHPwxgopqyvymiwRCx2OAr3DXKkOJQveoxtkCfAlRjM9NSoyGE4kmb2N_4NZty-RL-OJ3pN3mpvJWRWvLckRbsl1Wr5AivbuEFbMXzIu_yXDoCjIwJd7lCFCxfaVjugOjZ_689XPsLTLJyyrOzMp0c2GAACXQjgsDEs9tIxy00-aVAism6gmZvakWug9XaWXxVsvB56SrZDJv1VkyH47RnxIdzjg0VFMEZGXOwiVXHDt3I-wcQxw_JfKD7bMjRHlAlmkAUgNnCH6s5dkHiBrRlurDjdYP3Sl-_ziTSK4M5I6SoV_tOCHgllK-4hZL2_sR_pkPMqV_b7yCKIiqmcRaln7z9EW7tFBFXAVPHJuI9q49jAE1L3K68z9TaGCeOSk7Nigv6SBOjkG-K-aFXNtA30YjrpD5TTHIUDN83ZfX-H7X3pXTajR9nd3x3PVD1UJiUkNgtV-2hTdtRYknxRrNGW9l8F3LPjo4LFOMYUyIFufTTgg";
const BROKEN_VERIFICATION: &str =
	"opengrind://push-helper?v=1&m=CQkJCQkJCQkJCQkJyDppWOTwNsqlKwrb6tf-jHhljmgYYSP8UKYNJ9d2uwjMAkya8Z-dm8DRqcdCdJmBzBN2FIca3yFJ4JsFpQ8rM-kZxqEUpn8sIDnOzzyjCxDl34hOmE_7yH7b0m5wK52cSLtj5ppHVSdHetebc8PSRBtYTeKhs0fcd-0-2gVBKWcyEGzxygFhBBnBEDKf";
const UNPAIRED: &str =
	"opengrind://push-helper?v=1&m=CwsLCwsLCwsLCwsL06xzwuwD-Mev6yGd5AmQ2-6GWVQMJJtc-U-PI8zq5qiMA2BEbqxh4X57UQ4TsSgqHbmwBQvuEFjnD6F0pVhnvVhKiUm--0HeKk0vTw";
const REFUSED: &str =
	"opengrind://push-helper?v=1&m=CgoKCgoKCgoKCgoK0gA-86lBApxEpOKHLPr8YtFl9U_qXSA3kDFgS-l98fUrAw0cYxwH4qEBsrUen6TTXgVX1LuHhdhNaCGRnK9pBFpdf5ftrvdZ3E0s";
const LATER: &str =
	"opengrind://push-helper?v=1&m=DAwMDAwMDAwMDAwMj5F6mj12HwG31Qppl8PBfe_Q0qniAmJwcL5vTkeGDqAtUAaq3a7nVzFK4-PWnKr_IAED1dSYV9Mis73ySDnhDuUUoJc3e8CBRQ";
const LATER_RETRY_AFTER: &str =
	"opengrind://push-helper?v=1&m=DQ0NDQ0NDQ0NDQ0N2YUfa-2Ke5ynMVxbSMbogJrpG7jUwxQj0R7xoB7kWn3WDspie7hcSA4uRvgi61yZQqtQMYSG7mZY4COgh-q0X4F7M7UhGnQaGCGB4bBwMULKCMrnWcgpnmw";
const LATER_LONGEST_RETRY_AFTER: &str =
	"opengrind://push-helper?v=1&m=Dg4ODg4ODg4ODg4OzIcfVO0WWlAjMu-gutdVMz9KHAjkuzFcjLys-QLnEL-xZ_zKt86XDspxx0XSI00-rUTi035AJlioUY9sCG1vC9-T8LkMQ3NCvjH-kXUHl8HguktWt3H_hHwMPg";

fn nonce(byte: u8) -> Nonce {
	Nonce::Fixed([byte; NONCE_SIZE])
}

fn template() -> NotificationTemplate {
	NotificationTemplate::from_json(VECTOR_TEMPLATE.as_bytes()).unwrap()
}

fn outbound() -> Vec<(&'static str, SealedLink)> {
	let key = key();
	let account = account();
	let template = template();
	vec![
		(
			PAIR_OFFICIAL,
			sealed_pair(
				&key,
				1,
				&account,
				&HelperServer::Official,
				Some(&template),
				nonce(1),
			)
			.unwrap(),
		),
		(
			PAIR_CUSTOM,
			sealed_pair(
				&key,
				1,
				&account,
				&HelperServer::Custom(custom_server()),
				None,
				nonce(2),
			)
			.unwrap(),
		),
		(RENEW, sealed_renew(&key, 2, &account, nonce(3)).unwrap()),
		(
			FORGET,
			sealed_forget(&key, 3, std::slice::from_ref(&account), nonce(4))
				.unwrap(),
		),
		(
			TEMPLATE,
			sealed_template(&key, 4, &account, &template, nonce(5)).unwrap(),
		),
	]
}

fn paired(state: EnrollmentState, fcm_token: Option<&str>) -> AnswerMessage {
	AnswerMessage::Paired(Paired {
		state,
		enrollment: Enrollment {
			to: None,
			p256dh: P256DH.to_owned(),
			credential: Credential::AppKey(APP_KEY.to_owned()),
		},
		relay_key: relay_key(),
		fcm_token: fcm_token.map(str::to_owned),
	})
}

fn later(retry_after_seconds: Option<i64>) -> AnswerMessage {
	AnswerMessage::Later {
		retry_after_seconds,
	}
}

fn inbound() -> Vec<(&'static str, u8, Answer)> {
	let answer = |counter: i64, message: AnswerMessage| Answer {
		counter,
		account: account(),
		message,
	};
	vec![
		(
			PAIRED_READY,
			6,
			answer(1, paired(EnrollmentState::Ready, Some(FCM_TOKEN))),
		),
		(
			PAIRED_REGISTERING,
			7,
			answer(2, paired(EnrollmentState::Registering, None)),
		),
		(
			BROKEN_VERIFICATION,
			9,
			answer(
				4,
				AnswerMessage::Broken(Broken {
					cause: BrokenCause::Verification,
					code: "claim:debug-status".to_owned(),
					ts: 1_795_000_001,
				}),
			),
		),
		(REFUSED, 10, answer(5, AnswerMessage::Refused)),
		(UNPAIRED, 11, answer(6, AnswerMessage::Unpaired)),
		(LATER, 12, answer(7, later(None))),
		(LATER_RETRY_AFTER, 13, answer(8, later(Some(90)))),
		(LATER_LONGEST_RETRY_AFTER, 14, answer(9, later(Some(3_600)))),
	]
}

#[test]
fn the_vector_template_is_already_in_the_helpers_canonical_form() {
	assert_eq!(canonical(template().source()), VECTOR_TEMPLATE.as_bytes());
}

#[test]
fn open_grind_seals_the_outbound_vectors_byte_for_byte() {
	for (expected, link) in outbound() {
		assert_eq!(link.as_str(), expected);
	}
}

#[test]
fn open_grind_reads_the_helper_answer_vectors() {
	let other = PairingKey::generate().unwrap();
	for (vector, _, expected) in inbound() {
		let opened = read_answer(vector, &[&other, &key()]).unwrap();
		assert_eq!(opened.candidate, 1);
		assert_eq!(opened.answer, expected);
	}
}

#[test]
fn the_helper_answer_vectors_are_what_its_encoder_seals() {
	for (vector, byte, answer) in inbound() {
		assert_eq!(answer_link(&key(), &answer, nonce(byte)).as_str(), vector);
	}
}

use std::collections::BTreeMap;
use std::sync::OnceLock;

use relay_protocol::PushText;
use serde_json::Value;

const SOURCE_CATALOG: &str = "en";
const FALLBACK: &str = "PUSH_FALLBACK";

type Catalog = BTreeMap<String, String>;

fn catalogs() -> &'static BTreeMap<String, Catalog> {
	static CATALOGS: OnceLock<BTreeMap<String, Catalog>> = OnceLock::new();
	CATALOGS.get_or_init(|| parse(include_str!("strings.json")))
}

fn parse(json: &str) -> BTreeMap<String, Catalog> {
	let Ok(Value::Object(root)) = serde_json::from_str(json) else {
		return BTreeMap::new();
	};
	let Some(Value::Object(catalogs)) = root.get("catalogs") else {
		return BTreeMap::new();
	};
	catalogs
		.iter()
		.filter_map(|(locale, texts)| {
			let texts = texts
				.as_object()?
				.iter()
				.filter_map(|(name, text)| {
					Some((name.clone(), text.as_str()?.to_owned()))
				})
				.collect();
			Some((locale.clone(), texts))
		})
		.collect()
}

fn name(text: PushText) -> &'static str {
	match text {
		PushText::Someone => "push_someone",
		PushText::Message => "push_body_message",
		PushText::Picture => "push_body_picture",
		PushText::ExpiringImage => "push_body_expiring_image",
		PushText::Album => "push_body_album",
		PushText::AlbumReaction => "push_body_album_reaction",
		PushText::Audio => "push_body_audio",
		PushText::Video => "push_body_video",
		PushText::Gaymoji => "push_body_gaymoji",
		PushText::Gif => "push_body_gif",
		PushText::Location => "push_body_location",
		PushText::Tap => "push_body_tap",
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Words {
	locale: &'static str,
}

impl Default for Words {
	fn default() -> Self {
		Words {
			locale: SOURCE_CATALOG,
		}
	}
}

impl Words {
	pub fn for_language(language: Option<&str>) -> Words {
		language
			.and_then(|language| catalogs().get_key_value(language))
			.map_or_else(Words::default, |(locale, _)| Words { locale })
	}

	pub fn text(&self, text: PushText) -> String {
		self.named(name(text))
	}

	pub fn fallback(&self) -> String {
		self.named(FALLBACK)
	}

	fn named(&self, name: &str) -> String {
		[self.locale, SOURCE_CATALOG]
			.into_iter()
			.find_map(|locale| catalogs().get(locale)?.get(name))
			.map_or_else(|| name.to_owned(), String::clone)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	const EVERY_TEXT: [PushText; 12] = [
		PushText::Someone,
		PushText::Message,
		PushText::Picture,
		PushText::ExpiringImage,
		PushText::Album,
		PushText::AlbumReaction,
		PushText::Audio,
		PushText::Video,
		PushText::Gaymoji,
		PushText::Gif,
		PushText::Location,
		PushText::Tap,
	];

	#[test]
	fn english_has_a_text_for_every_push_text_and_the_fallback() {
		let words = Words::default();
		for text in EVERY_TEXT {
			assert_ne!(words.text(text), name(text), "{text:?}");
		}
		assert_eq!(words.fallback(), "New notification");
		assert_eq!(words.text(PushText::Someone), "Someone");
		assert_eq!(words.text(PushText::Tap), "Tapped you");
	}

	#[test]
	fn an_unknown_or_missing_language_reads_english() {
		for language in [None, Some("xx"), Some("")] {
			assert_eq!(Words::for_language(language), Words::default());
		}
	}

	#[test]
	fn a_catalog_without_a_text_falls_back_to_english() {
		let parsed =
			parse(r#"{"catalogs":{"en":{"push_someone":"Someone"},"de":{}}}"#);
		assert_eq!(parsed["de"].get("push_someone"), None);
		assert_eq!(parsed["en"]["push_someone"], "Someone");
	}

	#[test]
	fn a_malformed_catalog_file_parses_to_nothing_rather_than_panicking() {
		for json in ["", "[]", r#"{"catalogs":[]}"#] {
			assert!(parse(json).is_empty(), "{json}");
		}
	}
}

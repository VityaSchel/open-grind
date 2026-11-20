use relay_protocol::PushKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushSettings {
	pub enabled: bool,
	pub messages: bool,
	pub taps: bool,
	pub language: Option<String>,
}

impl Default for PushSettings {
	fn default() -> Self {
		PushSettings {
			enabled: false,
			messages: true,
			taps: true,
			language: None,
		}
	}
}

impl PushSettings {
	pub fn shows(&self, kind: PushKind) -> bool {
		self.enabled
			&& match kind {
				PushKind::Message => self.messages,
				PushKind::Tap => self.taps,
			}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn nothing_shows_until_notifications_are_enabled() {
		let settings = PushSettings::default();
		assert!(!settings.shows(PushKind::Message));
		assert!(!settings.shows(PushKind::Tap));
	}

	#[test]
	fn each_kind_follows_its_own_category_once_enabled() {
		let settings = PushSettings {
			enabled: true,
			taps: false,
			..PushSettings::default()
		};
		assert!(settings.shows(PushKind::Message));
		assert!(!settings.shows(PushKind::Tap));
	}
}

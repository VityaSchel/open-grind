use std::fmt;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Credential {
	Auth(String),
	AppKey(String),
}

impl fmt::Debug for Credential {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(match self {
			Credential::Auth(_) => "Auth(..)",
			Credential::AppKey(_) => "AppKey(..)",
		})
	}
}

use std::fmt;

use relay_protocol::Unwritten;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkError {
	TooLong,
	Scheme,
	Route,
	Authority,
	Path,
	Fragment,
	Query,
	UnknownParameter,
	DuplicateParameter,
	MissingParameter,
	Version,
	CarriedKey,
	SealEncoding,
	CannotOpen,
	Json,
	Counter,
	UnknownType,
	Field(Field),
	Template(TemplateFault),
	ServerUrl,
	VapidKey,
	NoAccounts,
	Random,
	Sealing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
	Type,
	Account,
	State,
	P256dh,
	AppKey,
	RelayKey,
	FcmToken,
	Cause,
	Code,
	Ts,
	RetryAfter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateFault {
	Json,
	NotAnObject,
	Version,
	Revision,
	NonAsciiKey,
	TooLarge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CounterError {
	NotPositive,
	Replayed,
	Backwards,
	Exhausted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairingError {
	Link(LinkError),
	Counter(CounterError),
	AccountMismatch,
	UnexpectedAnswer,
	NotPaired,
	Stored,
	Unwritten,
}

impl fmt::Display for LinkError {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		fmt::Debug::fmt(self, formatter)
	}
}

impl std::error::Error for LinkError {}

impl fmt::Display for CounterError {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		fmt::Debug::fmt(self, formatter)
	}
}

impl std::error::Error for CounterError {}

impl fmt::Display for PairingError {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		fmt::Debug::fmt(self, formatter)
	}
}

impl std::error::Error for PairingError {}

impl From<TemplateFault> for LinkError {
	fn from(fault: TemplateFault) -> LinkError {
		LinkError::Template(fault)
	}
}

impl From<LinkError> for PairingError {
	fn from(error: LinkError) -> PairingError {
		PairingError::Link(error)
	}
}

impl From<Unwritten> for PairingError {
	fn from(_: Unwritten) -> PairingError {
		PairingError::Unwritten
	}
}

impl From<CounterError> for PairingError {
	fn from(error: CounterError) -> PairingError {
		PairingError::Counter(error)
	}
}

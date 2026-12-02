use crate::error::CounterError;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OutboundCounter {
	last: i64,
}

impl OutboundCounter {
	pub fn new() -> OutboundCounter {
		OutboundCounter::default()
	}

	pub fn resume(last: i64) -> Result<OutboundCounter, CounterError> {
		if last < 0 {
			return Err(CounterError::NotPositive);
		}
		Ok(OutboundCounter { last })
	}

	pub fn last(&self) -> i64 {
		self.last
	}

	pub fn advance(&mut self) -> Result<i64, CounterError> {
		let next = self.last.checked_add(1).ok_or(CounterError::Exhausted)?;
		self.last = next;
		Ok(next)
	}
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InboundCounter {
	last: i64,
}

impl InboundCounter {
	pub fn new() -> InboundCounter {
		InboundCounter::default()
	}

	pub fn resume(last: i64) -> Result<InboundCounter, CounterError> {
		if last < 0 {
			return Err(CounterError::NotPositive);
		}
		Ok(InboundCounter { last })
	}

	pub fn last(&self) -> i64 {
		self.last
	}

	pub fn check(&self, counter: i64) -> Result<(), CounterError> {
		if counter <= 0 {
			Err(CounterError::NotPositive)
		} else if counter == self.last {
			Err(CounterError::Replayed)
		} else if counter < self.last {
			Err(CounterError::Backwards)
		} else {
			Ok(())
		}
	}

	pub fn accept(&mut self, counter: i64) -> Result<(), CounterError> {
		self.check(counter)?;
		self.last = counter;
		Ok(())
	}
}

#[cfg(test)]
mod tests;

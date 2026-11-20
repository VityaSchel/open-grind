const DIGITS: &[u8; 16] = b"0123456789abcdef";

pub(crate) fn encode(bytes: &[u8]) -> String {
	let mut out = String::with_capacity(bytes.len() * 2);
	for byte in bytes {
		out.push(char::from(DIGITS[usize::from(byte >> 4)]));
		out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
	}
	out
}

pub(crate) fn decode(hex: &str) -> Option<Vec<u8>> {
	let digits = hex.as_bytes();
	if !digits.len().is_multiple_of(2) {
		return None;
	}
	digits
		.chunks_exact(2)
		.map(|pair| Some(nibble(pair[0])? << 4 | nibble(pair[1])?))
		.collect()
}

fn nibble(digit: u8) -> Option<u8> {
	match digit {
		b'0'..=b'9' => Some(digit - b'0'),
		b'a'..=b'f' => Some(digit - b'a' + 10),
		b'A'..=b'F' => Some(digit - b'A' + 10),
		_ => None,
	}
}

#[cfg(test)]
mod tests {
	use super::{decode, encode};

	#[test]
	fn bytes_encode_as_lowercase_pairs() {
		assert_eq!(encode(&[0x00, 0x0f, 0xa5, 0xff]), "000fa5ff");
		assert_eq!(encode(&[]), "");
	}

	#[test]
	fn either_case_decodes_and_anything_else_is_rejected() {
		assert_eq!(decode("00fFa5"), Some(vec![0x00, 0xff, 0xa5]));
		assert_eq!(decode(""), Some(vec![]));
		for rejected in ["0", "0g", "é0", " 00", "0x00"] {
			assert_eq!(decode(rejected), None, "{rejected}");
		}
	}
}

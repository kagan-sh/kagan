const DIGITS: &[u8; 16] = b"0123456789abcdef";

/// Encodes bytes as lowercase hex.
#[must_use]
pub fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for &byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}

/// Decodes a hex string, either case, into bytes.
///
/// # Errors
///
/// The text is not an even-length run of hex digits.
pub fn decode(text: &str) -> Result<Vec<u8>, Error> {
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return Err(Error);
    }
    let mut out = Vec::with_capacity(pairs.len());
    for pair in pairs {
        let high = value(pair[0]).ok_or(Error)?;
        let low = value(pair[1]).ok_or(Error)?;
        out.push((high << 4) | low);
    }
    Ok(out)
}

fn value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("invalid hex")]
pub struct Error;

#[cfg(test)]
#[path = "hex_test.rs"]
mod tests;

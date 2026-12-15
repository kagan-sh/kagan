const STANDARD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL_SAFE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Encodes bytes as padded RFC 4648 standard base64.
#[must_use]
pub fn encode(bytes: &[u8]) -> String {
    encode_with(bytes, STANDARD, true)
}

/// Decodes padded RFC 4648 standard base64.
///
/// # Errors
///
/// The text is not padded standard base64, or has non-zero trailing bits.
pub fn decode(text: &str) -> Result<Vec<u8>, DecodeError> {
    decode_with(text, false, true)
}

/// Encodes bytes as unpadded RFC 4648 URL-safe base64.
#[must_use]
pub fn encode_url_safe_no_pad(bytes: &[u8]) -> String {
    encode_with(bytes, URL_SAFE, false)
}

/// Decodes unpadded RFC 4648 URL-safe base64.
///
/// # Errors
///
/// The text has a character outside the URL-safe alphabet, padding, or non-zero trailing bits.
pub fn decode_url_safe_no_pad(text: &str) -> Result<Vec<u8>, DecodeError> {
    decode_with(text, true, false)
}

fn encode_with(bytes: &[u8], table: &[u8; 64], pad: bool) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let a = chunk[0];
        let b = chunk.get(1).copied().unwrap_or(0);
        let c = chunk.get(2).copied().unwrap_or(0);
        out.push(char::from(table[usize::from(a >> 2)]));
        out.push(char::from(table[usize::from(((a & 0x03) << 4) | (b >> 4))]));
        if chunk.len() > 1 {
            out.push(char::from(table[usize::from(((b & 0x0f) << 2) | (c >> 6))]));
        } else if pad {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(char::from(table[usize::from(c & 0x3f)]));
        } else if pad {
            out.push('=');
        }
    }
    out
}

fn decode_with(text: &str, url_safe: bool, padded: bool) -> Result<Vec<u8>, DecodeError> {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let mut pad = 0;
    if bytes.last() == Some(&b'=') {
        if !padded {
            return Err(DecodeError);
        }
        while pad < 2 && bytes.len() > pad && bytes[bytes.len() - 1 - pad] == b'=' {
            pad += 1;
        }
        if bytes.len() > pad && bytes[bytes.len() - 1 - pad] == b'=' {
            return Err(DecodeError);
        }
        if !bytes.len().is_multiple_of(4) {
            return Err(DecodeError);
        }
    }
    let data = &bytes[..bytes.len() - pad];
    if padded {
        if !bytes.len().is_multiple_of(4) {
            return Err(DecodeError);
        }
    } else if data.len() != bytes.len() {
        return Err(DecodeError);
    }
    let (chunks, rest) = data.as_chunks::<4>();
    let mut out = Vec::with_capacity(chunks.len() * 3 + rest.len().saturating_sub(1));
    for chunk in chunks {
        let a = sextet(chunk[0], url_safe)?;
        let b = sextet(chunk[1], url_safe)?;
        let c = sextet(chunk[2], url_safe)?;
        let d = sextet(chunk[3], url_safe)?;
        out.push((a << 2) | (b >> 4));
        out.push((b << 4) | (c >> 2));
        out.push((c << 6) | d);
    }
    match rest {
        [] => {}
        [a, b] => {
            let a = sextet(*a, url_safe)?;
            let b = sextet(*b, url_safe)?;
            if b & 0x0f != 0 {
                return Err(DecodeError);
            }
            out.push((a << 2) | (b >> 4));
        }
        [a, b, c] => {
            let a = sextet(*a, url_safe)?;
            let b = sextet(*b, url_safe)?;
            let c = sextet(*c, url_safe)?;
            if c & 0x03 != 0 {
                return Err(DecodeError);
            }
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
        }
        _ => return Err(DecodeError),
    }
    Ok(out)
}

fn sextet(byte: u8, url_safe: bool) -> Result<u8, DecodeError> {
    match byte {
        b'A'..=b'Z' => Ok(byte - b'A'),
        b'a'..=b'z' => Ok(byte - b'a' + 26),
        b'0'..=b'9' => Ok(byte - b'0' + 52),
        b'+' if !url_safe => Ok(62),
        b'/' if !url_safe => Ok(63),
        b'-' if url_safe => Ok(62),
        b'_' if url_safe => Ok(63),
        _ => Err(DecodeError),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("invalid base64")]
pub struct DecodeError;

#[cfg(test)]
#[path = "base64_test.rs"]
mod tests;

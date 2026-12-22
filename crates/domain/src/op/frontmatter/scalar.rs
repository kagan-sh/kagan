use serde_json::{Number, Value};

use super::error::FrontmatterError;

pub(super) fn strip_plain_comment(text: &str) -> &str {
    for (index, byte) in text.bytes().enumerate() {
        if byte == b'#' && (index == 0 || matches!(text.as_bytes()[index - 1], b' ' | b'\t')) {
            return &text[..index];
        }
    }
    text
}

pub(super) fn parse_plain_scalar(text: &str, line_no: usize) -> Result<Value, FrontmatterError> {
    if matches!(text, "null" | "Null" | "NULL" | "~") {
        return Ok(Value::Null);
    }
    if matches!(text, "true" | "True" | "TRUE") {
        return Ok(Value::Bool(true));
    }
    if matches!(text, "false" | "False" | "FALSE") {
        return Ok(Value::Bool(false));
    }
    if matches!(text.as_bytes()[0], b'&' | b'*') {
        return Err(FrontmatterError::at(line_no, "anchors are not supported"));
    }
    if matches!(text.as_bytes()[0], b'!' | b'%' | b'@' | b'`' | b'|' | b'>') {
        return Err(FrontmatterError::at(line_no, "unsupported YAML indicator"));
    }
    if let Some(number) = parse_int(text) {
        return Ok(Value::Number(number));
    }
    if let Some(number) = parse_float(text) {
        return Ok(Value::Number(number));
    }
    Ok(Value::String(text.to_owned()))
}

fn parse_int(text: &str) -> Option<Number> {
    let (negative, body) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let (radix, digits) = match body.get(..2) {
        Some("0x") => (16, &body[2..]),
        Some("0o") => (8, &body[2..]),
        Some("0b") => (2, &body[2..]),
        _ => (10, body),
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    if radix == 10 && digits.len() > 1 && digits.starts_with('0') {
        return None;
    }
    if negative {
        i64::from_str_radix(&format!("-{digits}"), radix)
            .ok()
            .map(Number::from)
    } else {
        u64::from_str_radix(digits, radix).ok().map(Number::from)
    }
}

fn parse_float(text: &str) -> Option<Number> {
    if !text.bytes().any(|byte| matches!(byte, b'.' | b'e' | b'E')) {
        return None;
    }
    Number::from_f64(text.parse::<f64>().ok().filter(|value| value.is_finite())?)
}

pub(super) fn parse_single_quoted(
    text: &str,
    line_no: usize,
) -> Result<(String, usize), FrontmatterError> {
    parse_quoted_token(text, b'\'', line_no)
}

pub(super) fn parse_double_quoted(
    text: &str,
    line_no: usize,
) -> Result<(String, usize), FrontmatterError> {
    parse_quoted_token(text, b'"', line_no)
}

fn parse_quoted_token(
    text: &str,
    quote: u8,
    line_no: usize,
) -> Result<(String, usize), FrontmatterError> {
    let name = if quote == b'\'' { "single" } else { "double" };
    if text.as_bytes().first() != Some(&quote) {
        return Err(FrontmatterError::at(
            line_no,
            format!("expected a {name}-quoted string"),
        ));
    }
    let close = find_quote_close(text, quote).ok_or_else(|| {
        FrontmatterError::at(line_no, format!("unterminated {name}-quoted string"))
    })?;
    let value = parse_quoted_body(&text[1..close], quote, line_no)?;
    Ok((value, close + 1))
}

pub(super) fn parse_quoted_body(
    body: &str,
    quote: u8,
    start_line: usize,
) -> Result<String, FrontmatterError> {
    let double = quote == b'"';
    let bytes = body.as_bytes();
    let mut out = String::new();
    let mut state = FoldState::default();
    let mut at = 0;
    let mut line = start_line;
    while at < bytes.len() {
        let byte = bytes[at];
        if matches!(byte, b' ' | b'\t' | b'\n') {
            while at < bytes.len() {
                match bytes[at] {
                    b' ' | b'\t' => {
                        if !state.leading_blanks {
                            state.whitespaces.push(bytes[at] as char);
                        }
                        at += 1;
                    }
                    b'\n' => {
                        if state.leading_blanks {
                            state.trailing_breaks += 1;
                        } else {
                            state.whitespaces.clear();
                            state.leading_break = true;
                            state.leading_blanks = true;
                        }
                        line += 1;
                        at += 1;
                    }
                    _ => break,
                }
            }
            continue;
        }
        state.flush(&mut out);
        if !double && byte == b'\'' && bytes.get(at + 1) == Some(&b'\'') {
            out.push('\'');
            at += 2;
        } else if double && byte == b'\\' {
            let Some(&escape) = bytes.get(at + 1) else {
                return Err(FrontmatterError::at(line, "unterminated escape sequence"));
            };
            if escape == b'\n' {
                at += 2;
                line += 1;
                state.escaped_break();
            } else {
                let (decoded, next) = parse_escape(escape, bytes, at + 2, line)?;
                out.push(decoded);
                at = next;
            }
        } else if let Some(character) = body[at..].chars().next() {
            out.push(character);
            at += character.len_utf8();
        } else {
            break;
        }
    }
    state.flush(&mut out);
    Ok(out)
}

#[derive(Default)]
struct FoldState {
    whitespaces: String,
    leading_blanks: bool,
    leading_break: bool,
    trailing_breaks: usize,
}

impl FoldState {
    fn flush(&mut self, out: &mut String) {
        if self.leading_blanks {
            if self.leading_break && self.trailing_breaks == 0 {
                out.push(' ');
            } else {
                for _ in 0..self.trailing_breaks {
                    out.push('\n');
                }
            }
        } else if !self.whitespaces.is_empty() {
            out.push_str(&self.whitespaces);
        }
        self.whitespaces.clear();
        self.leading_blanks = false;
        self.leading_break = false;
        self.trailing_breaks = 0;
    }

    fn escaped_break(&mut self) {
        self.whitespaces.clear();
        self.leading_blanks = true;
        self.leading_break = false;
        self.trailing_breaks = 0;
    }
}

fn parse_escape(
    escape: u8,
    bytes: &[u8],
    start: usize,
    line: usize,
) -> Result<(char, usize), FrontmatterError> {
    let simple = match escape {
        b'0' => Some('\0'),
        b'a' => Some('\u{7}'),
        b'b' => Some('\u{8}'),
        b't' | b'\t' => Some('\t'),
        b'n' => Some('\n'),
        b'v' => Some('\u{b}'),
        b'f' => Some('\u{c}'),
        b'r' => Some('\r'),
        b'e' => Some('\u{1b}'),
        b' ' => Some(' '),
        b'"' => Some('"'),
        b'/' => Some('/'),
        b'\\' => Some('\\'),
        b'N' => Some('\u{85}'),
        b'_' => Some('\u{a0}'),
        b'L' => Some('\u{2028}'),
        b'P' => Some('\u{2029}'),
        _ => None,
    };
    if let Some(character) = simple {
        return Ok((character, start));
    }
    let width = match escape {
        b'x' => 2,
        b'u' => 4,
        b'U' => 8,
        _ => return Err(FrontmatterError::at(line, "invalid escape sequence")),
    };
    let mut code = 0u32;
    for offset in 0..width {
        let Some(&byte) = bytes.get(start + offset) else {
            return Err(FrontmatterError::at(line, "incomplete escape sequence"));
        };
        let digit = match byte {
            b'0'..=b'9' => u32::from(byte - b'0'),
            b'a'..=b'f' => u32::from(byte - b'a' + 10),
            b'A'..=b'F' => u32::from(byte - b'A' + 10),
            _ => return Err(FrontmatterError::at(line, "invalid hex escape")),
        };
        code = code
            .checked_mul(16)
            .and_then(|value| value.checked_add(digit))
            .ok_or_else(|| FrontmatterError::at(line, "invalid escape"))?;
    }
    let character =
        char::from_u32(code).ok_or_else(|| FrontmatterError::at(line, "invalid unicode escape"))?;
    Ok((character, start + width))
}

pub(super) fn find_quote_close(text: &str, quote: u8) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut at = 1;
    if quote == b'\'' {
        while at < bytes.len() {
            if bytes[at] == b'\'' {
                if bytes.get(at + 1) == Some(&b'\'') {
                    at += 2;
                    continue;
                }
                return Some(at);
            }
            at += 1;
        }
        return None;
    }
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'"' => return Some(at),
            _ => at += 1,
        }
    }
    None
}

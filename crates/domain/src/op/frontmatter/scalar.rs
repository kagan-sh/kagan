use serde_json::{Number, Value};

use super::FrontmatterError;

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
    let mut chars = text.char_indices().peekable();
    if !matches!(chars.next(), Some((_, '\''))) {
        return Err(FrontmatterError::at(
            line_no,
            "expected a single-quoted string",
        ));
    }
    let mut out = String::new();
    loop {
        match chars.next() {
            Some((_, '\'')) => {
                if matches!(chars.peek(), Some((_, '\''))) {
                    chars.next();
                    out.push('\'');
                } else {
                    let end = chars.peek().map_or(text.len(), |(index, _)| *index);
                    return Ok((out, end));
                }
            }
            Some((_, c)) => out.push(c),
            None => {
                return Err(FrontmatterError::at(
                    line_no,
                    "unterminated single-quoted string",
                ));
            }
        }
    }
}

pub(super) fn parse_double_quoted(
    text: &str,
    line_no: usize,
) -> Result<(String, usize), FrontmatterError> {
    let mut chars = text.char_indices().peekable();
    if !matches!(chars.next(), Some((_, '"'))) {
        return Err(FrontmatterError::at(
            line_no,
            "expected a double-quoted string",
        ));
    }
    let mut out = String::new();
    loop {
        match chars.next() {
            Some((_, '"')) => {
                let end = chars.peek().map_or(text.len(), |(index, _)| *index);
                return Ok((out, end));
            }
            Some((_, '\\')) => parse_escape(&mut chars, &mut out, line_no)?,
            Some((_, c)) => out.push(c),
            None => {
                return Err(FrontmatterError::at(
                    line_no,
                    "unterminated double-quoted string",
                ));
            }
        }
    }
}

fn parse_escape(
    chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
    out: &mut String,
    line_no: usize,
) -> Result<(), FrontmatterError> {
    let (_, escape) = chars
        .next()
        .ok_or_else(|| FrontmatterError::at(line_no, "unterminated escape sequence"))?;
    let simple = match escape {
        '0' => Some('\0'),
        'a' => Some('\u{7}'),
        'b' => Some('\u{8}'),
        't' | '\t' => Some('\t'),
        'n' => Some('\n'),
        'v' => Some('\u{b}'),
        'f' => Some('\u{c}'),
        'r' => Some('\r'),
        'e' => Some('\u{1b}'),
        ' ' => Some(' '),
        '"' => Some('"'),
        '/' => Some('/'),
        '\\' => Some('\\'),
        'N' => Some('\u{85}'),
        '_' => Some('\u{a0}'),
        'L' => Some('\u{2028}'),
        'P' => Some('\u{2029}'),
        _ => None,
    };
    if let Some(c) = simple {
        out.push(c);
        return Ok(());
    }
    let width = match escape {
        'x' => 2,
        'u' => 4,
        'U' => 8,
        '\n' | '\r' => {
            while matches!(chars.peek(), Some((_, c)) if matches!(c, ' ' | '\t')) {
                chars.next();
            }
            return Ok(());
        }
        _ => return Err(FrontmatterError::at(line_no, "invalid escape sequence")),
    };
    let mut code = 0u32;
    for _ in 0..width {
        let (_, c) = chars
            .next()
            .ok_or_else(|| FrontmatterError::at(line_no, "incomplete escape sequence"))?;
        let digit = c
            .to_digit(16)
            .ok_or_else(|| FrontmatterError::at(line_no, "invalid hex escape"))?;
        code = code
            .checked_mul(16)
            .and_then(|value| value.checked_add(digit))
            .ok_or_else(|| FrontmatterError::at(line_no, "invalid escape"))?;
    }
    let c = char::from_u32(code)
        .ok_or_else(|| FrontmatterError::at(line_no, "invalid unicode escape"))?;
    out.push(c);
    Ok(())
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

pub(super) fn fold_quoted(body: &str, quote: u8) -> String {
    let lines: Vec<&str> = body.split('\n').collect();
    if lines.len() == 1 {
        return body.to_owned();
    }
    let mut out = String::new();
    out.push_str(lines[0].trim_end_matches([' ', '\t']));
    let mut i = 1;
    while i < lines.len() {
        if quote == b'"' && ends_with_unescaped_backslash(lines[i - 1]) {
            out.push('\n');
            out.push_str(lines[i]);
            i += 1;
            continue;
        }
        let mut blanks: usize = 0;
        while i < lines.len() && lines[i].trim().is_empty() {
            blanks += 1;
            i += 1;
        }
        if i >= lines.len() {
            for _ in 0..blanks.saturating_sub(1) {
                out.push('\n');
            }
            break;
        }
        if blanks == 0 {
            out.push(' ');
        } else {
            for _ in 0..blanks {
                out.push('\n');
            }
        }
        out.push_str(lines[i].trim_matches([' ', '\t']));
        i += 1;
    }
    out
}

fn ends_with_unescaped_backslash(line: &str) -> bool {
    line.bytes().rev().take_while(|byte| *byte == b'\\').count() % 2 == 1
}

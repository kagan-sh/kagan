use serde_json::{Map, Value};

use super::scalar::{parse_double_quoted, parse_plain_scalar, parse_single_quoted};
use super::{FrontmatterError, check_depth, insert};

pub(super) fn parse_value(
    text: &str,
    start: usize,
    depth: usize,
    line_no: usize,
) -> Result<(Value, usize), FrontmatterError> {
    check_depth(depth, line_no)?;
    let at = skip_spaces(text, start);
    let first = text[at..]
        .chars()
        .next()
        .ok_or_else(|| FrontmatterError::at(line_no, "unexpected end of flow value"))?;
    match first {
        '[' => parse_flow_sequence(text, at, depth, line_no),
        '{' => parse_flow_mapping(text, at, depth, line_no),
        '\'' => {
            let (value, end) = parse_single_quoted(&text[at..], line_no)?;
            Ok((Value::String(value), at + end))
        }
        '"' => {
            let (value, end) = parse_double_quoted(&text[at..], line_no)?;
            Ok((Value::String(value), at + end))
        }
        _ => {
            let end = flow_plain_end(text, at);
            let raw = text[at..end].trim();
            if raw.is_empty() {
                return Err(FrontmatterError::at(line_no, "empty flow value"));
            }
            Ok((parse_plain_scalar(raw, line_no)?, end))
        }
    }
}

fn flow_plain_end(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let mut at = start;
    while at < bytes.len() && !matches!(bytes[at], b',' | b']' | b'}') {
        at += 1;
    }
    at
}

fn parse_flow_sequence(
    text: &str,
    start: usize,
    depth: usize,
    line_no: usize,
) -> Result<(Value, usize), FrontmatterError> {
    check_depth(depth, line_no)?;
    let mut items = Vec::new();
    let mut at = skip_spaces(text, start + 1);
    if text[at..].starts_with(']') {
        return Ok((Value::Array(items), at + 1));
    }
    loop {
        let (value, end) = parse_value(text, at, depth + 1, line_no)?;
        items.push(value);
        at = skip_spaces(text, end);
        match text[at..].chars().next() {
            Some(',') => {
                at = skip_spaces(text, at + 1);
                if text[at..].starts_with(']') {
                    return Ok((Value::Array(items), at + 1));
                }
            }
            Some(']') => return Ok((Value::Array(items), at + 1)),
            _ => {
                return Err(FrontmatterError::at(line_no, "unterminated flow sequence"));
            }
        }
    }
}

fn parse_flow_mapping(
    text: &str,
    start: usize,
    depth: usize,
    line_no: usize,
) -> Result<(Value, usize), FrontmatterError> {
    check_depth(depth, line_no)?;
    let mut map = Map::new();
    let mut at = skip_spaces(text, start + 1);
    if text[at..].starts_with('}') {
        return Ok((Value::Object(map), at + 1));
    }
    loop {
        let (key, end) = if text[at..].starts_with(['\'', '"']) {
            let quoted = &text[at..];
            let (key, len) = if quoted.starts_with('\'') {
                parse_single_quoted(quoted, line_no)?
            } else {
                parse_double_quoted(quoted, line_no)?
            };
            (key, at + len)
        } else {
            let end = text[at..].find(':').map_or(text.len(), |index| at + index);
            let key = text[at..end].trim().to_owned();
            if key.is_empty() {
                return Err(FrontmatterError::at(line_no, "empty flow key"));
            }
            (key, end)
        };
        at = skip_spaces(text, end);
        if !text[at..].starts_with(':') {
            return Err(FrontmatterError::at(
                line_no,
                "expected ':' in flow mapping",
            ));
        }
        at = skip_spaces(text, at + 1);
        let (value, end) = parse_value(text, at, depth + 1, line_no)?;
        insert(&mut map, key, value, line_no)?;
        at = skip_spaces(text, end);
        match text[at..].chars().next() {
            Some(',') => {
                at = skip_spaces(text, at + 1);
                if text[at..].starts_with('}') {
                    return Ok((Value::Object(map), at + 1));
                }
            }
            Some('}') => return Ok((Value::Object(map), at + 1)),
            _ => {
                return Err(FrontmatterError::at(line_no, "unterminated flow mapping"));
            }
        }
    }
}

fn skip_spaces(text: &str, mut at: usize) -> usize {
    let bytes = text.as_bytes();
    while at < bytes.len() && matches!(bytes[at], b' ' | b'\t') {
        at += 1;
    }
    at
}

use serde_json::{Map, Value};

use super::{insert, parse_double_quoted, parse_plain_scalar, parse_single_quoted};

const MAX_DEPTH: usize = 128;

fn check_depth(depth: usize) -> Result<(), String> {
    if depth > MAX_DEPTH {
        Err("frontmatter nesting is too deep".into())
    } else {
        Ok(())
    }
}

pub(super) fn parse_value(
    text: &str,
    start: usize,
    depth: usize,
) -> Result<(Value, usize), String> {
    check_depth(depth)?;
    let at = skip_spaces(text, start);
    let first = text[at..]
        .chars()
        .next()
        .ok_or("unexpected end of flow value")?;
    match first {
        '[' => parse_flow_sequence(text, at, depth),
        '{' => parse_flow_mapping(text, at, depth),
        '\'' => {
            let (value, end) = parse_single_quoted(&text[at..])?;
            Ok((Value::String(value), at + end))
        }
        '"' => {
            let (value, end) = parse_double_quoted(&text[at..])?;
            Ok((Value::String(value), at + end))
        }
        _ => {
            let end = flow_plain_end(text, at);
            let raw = text[at..end].trim();
            if raw.is_empty() {
                return Err("empty flow value".into());
            }
            Ok((parse_plain_scalar(raw)?, end))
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

fn parse_flow_sequence(text: &str, start: usize, depth: usize) -> Result<(Value, usize), String> {
    check_depth(depth)?;
    let mut items = Vec::new();
    let mut at = skip_spaces(text, start + 1);
    if text[at..].starts_with(']') {
        return Ok((Value::Array(items), at + 1));
    }
    loop {
        let (value, end) = parse_value(text, at, depth + 1)?;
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
            _ => return Err("unterminated flow sequence".into()),
        }
    }
}

fn parse_flow_mapping(text: &str, start: usize, depth: usize) -> Result<(Value, usize), String> {
    check_depth(depth)?;
    let mut map = Map::new();
    let mut at = skip_spaces(text, start + 1);
    if text[at..].starts_with('}') {
        return Ok((Value::Object(map), at + 1));
    }
    loop {
        let (key, end) = if text[at..].starts_with(['\'', '"']) {
            let quoted = &text[at..];
            let (key, len) = if quoted.starts_with('\'') {
                parse_single_quoted(quoted)?
            } else {
                parse_double_quoted(quoted)?
            };
            (key, at + len)
        } else {
            let end = text[at..].find(':').map_or(text.len(), |index| at + index);
            let key = text[at..end].trim().to_owned();
            if key.is_empty() {
                return Err("empty flow key".into());
            }
            (key, end)
        };
        at = skip_spaces(text, end);
        if !text[at..].starts_with(':') {
            return Err("expected ':' in flow mapping".into());
        }
        at = skip_spaces(text, at + 1);
        let (value, end) = parse_value(text, at, depth + 1)?;
        insert(&mut map, key, value)?;
        at = skip_spaces(text, end);
        match text[at..].chars().next() {
            Some(',') => {
                at = skip_spaces(text, at + 1);
                if text[at..].starts_with('}') {
                    return Ok((Value::Object(map), at + 1));
                }
            }
            Some('}') => return Ok((Value::Object(map), at + 1)),
            _ => return Err("unterminated flow mapping".into()),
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

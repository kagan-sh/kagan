use super::super::languages::{Family, Features, Spec};
use super::js::{jsx_tag, looks_like_jsx};
use super::{
    Expect, Token, byte, classify, comment_end, emit, ident_end, is_dot_token, is_ident_start,
    line_end, nested_block_comment_end, next_nonspace_byte, number_end, punctuation, quoted_end,
    starts, step,
};

pub(super) fn scan_code(spec: &Spec, text: &str, base: usize, out: &mut Vec<Token>) {
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut expect = Expect::None;
    let mut after_dot = false;
    let mut line_start = true;
    let rust = spec.family == Family::Rust;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\n' {
            line_start = true;
            i += 1;
            continue;
        }
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if line_start && spec.features.has(Features::PREPROCESSOR) && b == b'#' {
            let end = ident_end(text, i + 1);
            emit(out, base, i, end, "keyword");
            i = end;
            line_start = false;
            continue;
        }
        if rust && let Some(end) = rust_comment(text, i, base, out) {
            i = end;
            continue;
        }
        if !rust && let Some(end) = comment_end(spec, text, i) {
            emit(out, base, i, end, "comment");
            i = end;
            line_start = false;
            continue;
        }
        if rust && let Some(end) = rust_prefix(text, i, base, out, &mut expect, &mut after_dot) {
            i = end;
            line_start = false;
            continue;
        }
        if let Some(end) = sigil(spec, text, i, base, out, &mut after_dot) {
            i = end;
            line_start = false;
            continue;
        }
        if b == b'"' || b == b'\'' || b == b'`' {
            let end = quoted_end(text, i, b, rust || b == b'`');
            emit(out, base, i, end, "string");
            i = end;
            expect = Expect::None;
            after_dot = false;
            line_start = false;
            continue;
        }
        if b == b'<' && spec.features.has(Features::JSX) && looks_like_jsx(text, i) {
            i = jsx_tag(text, i, base, out);
            expect = Expect::None;
            after_dot = false;
            line_start = false;
            continue;
        }
        if b.is_ascii_digit() {
            let end = number_end(text, i);
            emit(out, base, i, end, spec.number_token);
            i = end;
            expect = Expect::None;
            after_dot = false;
            line_start = false;
            continue;
        }
        if is_ident_start(b) {
            let end = ident_end(text, i);
            let word = text.get(i..end).unwrap_or("");
            let called = next_nonspace_byte(text, end) == Some(b'(')
                || (rust && byte(text, end) == Some(b'!'));
            let (name, next_expect) = classify(spec, word, expect, after_dot, called);
            emit(out, base, i, end, name);
            expect = next_expect;
            after_dot = false;
            i = end;
            line_start = false;
            continue;
        }
        if let Some((name, end)) = punctuation(text, i, b) {
            emit(out, base, i, end, name);
            after_dot = is_dot_token(text, i, b);
            expect = Expect::None;
            i = end;
            line_start = false;
            continue;
        }
        i = step(text, i);
        line_start = false;
    }
}

fn sigil(
    spec: &Spec,
    text: &str,
    i: usize,
    base: usize,
    out: &mut Vec<Token>,
    after_dot: &mut bool,
) -> Option<usize> {
    let b = byte(text, i).unwrap_or(0);
    if b == b'@' && spec.features.has(Features::ATTRIBUTES) {
        let end = ident_end(text, i + 1);
        if end > i + 1 {
            emit(out, base, i, end, "attribute");
            *after_dot = false;
            return Some(end);
        }
    }
    if b == b'$'
        && spec.features.has(Features::DOLLAR_VARS)
        && byte(text, i + 1).is_some_and(is_ident_start)
    {
        let end = ident_end(text, i + 1);
        emit(out, base, i, end, "variable.special");
        *after_dot = false;
        return Some(end);
    }
    None
}

fn rust_comment(text: &str, i: usize, base: usize, out: &mut Vec<Token>) -> Option<usize> {
    if starts(text, i, "//") {
        let end = line_end(text, i);
        emit(out, base, i, end, "comment");
        return Some(end);
    }
    if starts(text, i, "/*") {
        let end = nested_block_comment_end(text, i, "/*", "*/");
        emit(out, base, i, end, "comment");
        return Some(end);
    }
    None
}

fn rust_prefix(
    text: &str,
    i: usize,
    base: usize,
    out: &mut Vec<Token>,
    expect: &mut Expect,
    after_dot: &mut bool,
) -> Option<usize> {
    if starts(text, i, "#[") || starts(text, i, "#![") {
        let bracket = if starts(text, i, "#![") { i + 2 } else { i + 1 };
        let end = attribute_end(text, bracket);
        emit(out, base, i, end, "attribute");
        return Some(end);
    }
    let b = byte(text, i).unwrap_or(0);
    if matches!(b, b'r' | b'b')
        && let Some(end) = rust_raw_string_end(text, i)
    {
        emit(out, base, i, end, "string");
        *expect = Expect::None;
        *after_dot = false;
        return Some(end);
    }
    if b == b'\'' {
        let end = if let Some(end) = rust_char_end(text, i) {
            emit(out, base, i, end, "string");
            end
        } else {
            let end = ident_end(text, i + 1).max(i + 1);
            emit(out, base, i, end, "variable.special");
            end
        };
        *expect = Expect::None;
        *after_dot = false;
        return Some(end);
    }
    None
}

fn rust_raw_string_end(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = start;
    if bytes.get(i) == Some(&b'b') {
        i += 1;
    }
    if bytes.get(i) != Some(&b'r') {
        return None;
    }
    i += 1;
    let mut hashes = 0;
    while bytes.get(i) == Some(&b'#') {
        hashes += 1;
        i += 1;
    }
    if bytes.get(i) != Some(&b'"') {
        return None;
    }
    i += 1;
    let mut j = i;
    while j < len {
        if bytes[j] == b'"' {
            let suffix = j + 1;
            if suffix + hashes <= len
                && bytes
                    .get(suffix..suffix + hashes)
                    .is_some_and(|rest| rest.iter().all(|&b| b == b'#'))
            {
                return Some(suffix + hashes);
            }
        }
        j += 1;
    }
    Some(len)
}

fn rust_char_end(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let i = start + 1;
    if i >= len {
        return None;
    }
    if bytes[i] == b'\\' {
        let mut j = i + 1;
        let mut steps = 0;
        while j < len && steps < 12 {
            if bytes[j] == b'\'' {
                return Some(j + 1);
            }
            if bytes[j] == b'\n' {
                return None;
            }
            j = step(text, j);
            steps += 1;
        }
        return None;
    }
    let j = step(text, i);
    (bytes.get(j) == Some(&b'\'')).then_some(j + 1)
}

pub(super) fn attribute_end(text: &str, start: usize) -> usize {
    let mut i = start;
    while byte(text, i) == Some(b'[') {
        i += 1;
    }
    let mut depth = 1usize;
    while i < text.len() {
        match byte(text, i) {
            Some(b'[') => {
                depth += 1;
                i += 1;
            }
            Some(b']') => {
                depth -= 1;
                i += 1;
                if depth == 0 {
                    return i;
                }
            }
            Some(b'"') => i = quoted_end(text, i, b'"', true),
            _ => i = step(text, i),
        }
    }
    text.len()
}

use super::super::languages::{Features, Spec};
use super::code::attribute_end;
use super::{
    Expect, Token, byte, classify, comment_end, emit, ident_end, is_dot_token, is_ident_start,
    next_nonspace_byte, number_end, punctuation, quoted_end, starts, step,
};

fn looks_like_jsx(text: &str, i: usize) -> bool {
    let bytes = text.as_bytes();
    let Some(&next) = bytes.get(i + 1) else {
        return false;
    };
    if next == b'/' {
        return bytes.get(i + 2).is_some_and(|b| is_ident_start(*b));
    }
    if !is_ident_start(next) {
        return false;
    }
    let mut j = i;
    while j > 0 && bytes[j - 1].is_ascii_whitespace() {
        j -= 1;
    }
    if j == 0 {
        return true;
    }
    let prev = bytes[j - 1];
    if matches!(
        prev,
        b'=' | b'(' | b'[' | b'{' | b',' | b':' | b';' | b'>' | b'|' | b'&' | b'?'
    ) {
        return true;
    }
    let end = j;
    while j > 0 && (bytes[j - 1].is_ascii_alphanumeric() || bytes[j - 1] == b'_') {
        j -= 1;
    }
    text.get(j..end) == Some("return")
}

fn jsx_tag(text: &str, start: usize, base: usize, out: &mut Vec<Token>) -> usize {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = start + 1;
    if byte(text, i) == Some(b'/') {
        i += 1;
    }
    emit(out, base, start, i, "punctuation.bracket");
    let name_end = ident_end(text, i);
    emit(out, base, i, name_end, "tag");
    i = name_end;
    while i < len {
        if starts(text, i, "/>") {
            emit(out, base, i, i + 2, "punctuation.bracket");
            return i + 2;
        }
        if bytes[i] == b'>' {
            emit(out, base, i, i + 1, "punctuation.bracket");
            return i + 1;
        }
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let end = quoted_end(text, i, bytes[i], true);
            emit(out, base, i, end, "string");
            i = end;
            continue;
        }
        if bytes[i] == b'{' {
            let end = attribute_end(text, i);
            emit(out, base, i, end, "punctuation.bracket");
            i = end;
            continue;
        }
        if is_ident_start(bytes[i]) {
            let end = ident_end(text, i);
            emit(out, base, i, end, "attribute");
            i = end;
            continue;
        }
        if let Some((name, end)) = punctuation(text, i, bytes[i]) {
            emit(out, base, i, end, name);
            i = end;
            continue;
        }
        i = step(text, i);
    }
    len
}

pub(super) fn scan_js(spec: &Spec, text: &str, base: usize, out: &mut Vec<Token>) {
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut expect = Expect::None;
    let mut after_dot = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if let Some(end) = comment_end(spec, text, i) {
            emit(out, base, i, end, "comment");
            i = end;
            continue;
        }
        if b == b'"' || b == b'\'' {
            let end = quoted_end(text, i, b, false);
            emit(out, base, i, end, "string");
            i = end;
            expect = Expect::None;
            after_dot = false;
            continue;
        }
        if b == b'`' {
            let end = quoted_end(text, i, b, true);
            emit(out, base, i, end, "string");
            i = end;
            expect = Expect::None;
            after_dot = false;
            continue;
        }
        if b == b'@' {
            let end = ident_end(text, i + 1);
            if end > i + 1 {
                emit(out, base, i, end, "attribute");
                i = end;
                after_dot = false;
                continue;
            }
        }
        if b == b'<' && spec.features.has(Features::JSX) && looks_like_jsx(text, i) {
            i = jsx_tag(text, i, base, out);
            expect = Expect::None;
            after_dot = false;
            continue;
        }
        if b.is_ascii_digit() {
            let end = number_end(text, i);
            emit(out, base, i, end, spec.number_token);
            i = end;
            expect = Expect::None;
            after_dot = false;
            continue;
        }
        if is_ident_start(b) {
            let end = ident_end(text, i);
            let word = text.get(i..end).unwrap_or("");
            let called = next_nonspace_byte(text, end) == Some(b'(');
            let (name, next_expect) = classify(spec, word, expect, after_dot, called);
            emit(out, base, i, end, name);
            expect = next_expect;
            after_dot = false;
            i = end;
            continue;
        }
        if let Some((name, end)) = punctuation(text, i, b) {
            emit(out, base, i, end, name);
            after_dot = is_dot_token(text, i, b);
            expect = Expect::None;
            i = end;
            continue;
        }
        i = step(text, i);
    }
}

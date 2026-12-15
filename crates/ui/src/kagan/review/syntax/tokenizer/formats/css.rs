use super::super::languages::Spec;
use super::super::{
    Expect, Token, byte, classify, comment_end, emit, ident_end, is_ident_start,
    next_nonspace_byte, number_end, punctuation, quoted_end, step,
};
use super::prev_nonspace;

fn css_hash(text: &str, i: usize, in_value: bool, base: usize, out: &mut Vec<Token>) -> usize {
    let bytes = text.as_bytes();
    if in_value && byte(text, i + 1).is_some_and(|c| c.is_ascii_hexdigit()) {
        let mut j = i + 1;
        while j < bytes.len() && bytes[j].is_ascii_hexdigit() {
            j += 1;
        }
        emit(out, base, i, j, "constant.builtin");
        j
    } else {
        emit(out, base, i, i + 1, "punctuation.special");
        i + 1
    }
}

fn css_variable(text: &str, i: usize, in_value: bool, base: usize, out: &mut Vec<Token>) -> usize {
    let b = text.as_bytes()[i];
    let start = i + if b == b'$' { 1 } else { 2 };
    let end = ident_end(text, start).max(start);
    let name = if !in_value && next_nonspace_byte(text, end) == Some(b':') {
        "property"
    } else {
        "variable.special"
    };
    emit(out, base, i, end, name);
    end
}

fn css_ident(
    spec: &Spec,
    text: &str,
    i: usize,
    in_value: bool,
    base: usize,
    out: &mut Vec<Token>,
) -> usize {
    let end = ident_end(text, i);
    let next = next_nonspace_byte(text, end);
    let prev = prev_nonspace(text, i);
    let name = if !in_value && next == Some(b':') && matches!(prev, Some(b'{' | b';' | b'}')) {
        "property"
    } else if next == Some(b'(') {
        "function"
    } else {
        let word = text.get(i..end).unwrap_or("");
        let (name, _) = classify(spec, word, Expect::None, false, false);
        if in_value {
            if name == "variable" { "constant" } else { name }
        } else if matches!(prev, Some(b'.' | b'#')) {
            "property"
        } else {
            "tag"
        }
    };
    emit(out, base, i, end, name);
    end
}

pub(crate) fn scan_css(spec: &Spec, text: &str, base: usize, out: &mut Vec<Token>) {
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut in_value = false;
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
            continue;
        }
        if b == b'@' && byte(text, i + 1).is_some_and(is_ident_start) {
            let end = ident_end(text, i + 1);
            emit(out, base, i, end, "keyword");
            i = end;
            continue;
        }
        if b == b'#' {
            i = css_hash(text, i, in_value, base, out);
            continue;
        }
        if b == b'$' || (b == b'-' && byte(text, i + 1) == Some(b'-')) {
            i = css_variable(text, i, in_value, base, out);
            continue;
        }
        if b.is_ascii_digit()
            || (b == b'.' && byte(text, i + 1).is_some_and(|c| c.is_ascii_digit()))
        {
            let end = number_end(text, i);
            emit(out, base, i, end, "number");
            i = end;
            continue;
        }
        if b == b'!' && byte(text, i + 1).is_some_and(is_ident_start) {
            let end = ident_end(text, i + 1);
            emit(out, base, i, end, "keyword");
            i = end;
            continue;
        }
        if is_ident_start(b) {
            i = css_ident(spec, text, i, in_value, base, out);
            continue;
        }
        if b == b'{' || b == b'}' {
            emit(out, base, i, i + 1, "punctuation.bracket");
            in_value = false;
            i += 1;
            continue;
        }
        if b == b':' || b == b';' || b == b',' {
            emit(out, base, i, i + 1, "punctuation.delimiter");
            in_value = b == b':';
            i += 1;
            continue;
        }
        if let Some((name, end)) = punctuation(text, i, b) {
            emit(out, base, i, end, name);
            i = end;
            continue;
        }
        i = step(text, i);
    }
}

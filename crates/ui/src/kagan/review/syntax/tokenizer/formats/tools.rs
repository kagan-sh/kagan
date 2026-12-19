use super::super::languages::Spec;
use super::super::{
    Expect, Token, byte, classify, count_work, emit, ident_end, is_ident_start, line_end,
    number_end, punctuation, quoted_end, scan_nested, step,
};
use super::trim_end_range;

pub(crate) fn scan_diff(text: &str, base: usize, out: &mut Vec<Token>) {
    let mut pos = 0;
    while pos < text.len() {
        let end = line_end(text, pos);
        let line = text.get(pos..end).unwrap_or("");
        let name = if line.starts_with("diff ") || line.starts_with("index ") {
            Some("comment")
        } else if line.starts_with("--- ") {
            Some("keyword")
        } else if line.starts_with("+++ ") {
            Some("string")
        } else if line.starts_with("@@") || line.starts_with("\\ ") {
            Some("comment")
        } else if line.starts_with('+') {
            Some("string")
        } else if line.starts_with('-') {
            Some("keyword")
        } else {
            None
        };
        if let Some(name) = name {
            emit(out, base, pos, end, name);
        }
        pos = if end < text.len() {
            end + 1
        } else {
            text.len()
        };
    }
}

fn make_variable_end(text: &str, start: usize, end: usize) -> usize {
    let bytes = text.as_bytes();
    let Some(&next) = bytes.get(start + 1) else {
        return (start + 1).min(end);
    };
    if next == b'(' {
        let mut depth = 1usize;
        let mut i = start + 2;
        while i < end && depth > 0 {
            count_work(1);
            if bytes[i] == b'(' {
                depth += 1;
            } else if bytes[i] == b')' {
                depth -= 1;
            }
            i += 1;
        }
        return i.min(end);
    }
    if next == b'{' {
        return text
            .get(start + 2..end)
            .and_then(|rest| rest.find('}'))
            .map_or(end, |offset| start + 2 + offset + 1);
    }
    if is_ident_start(next) {
        return ident_end(text, start + 1).min(end);
    }
    (start + 2).min(end)
}

fn scan_make_line(
    spec: &Spec,
    text: &str,
    start: usize,
    end: usize,
    base: usize,
    out: &mut Vec<Token>,
) {
    let bytes = text.as_bytes();
    let mut i = start;
    while i < end && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= end {
        return;
    }
    if bytes[i] == b'#' {
        emit(out, base, i, end, "comment");
        return;
    }
    let mut j = i;
    let mut paren = 0usize;
    let mut colon = None;
    while j < end {
        count_work(1);
        let b = bytes[j];
        if b == b'#' {
            break;
        }
        if b == b'$' && byte(text, j + 1) == Some(b'(') {
            paren += 1;
        } else if b == b')' && paren > 0 {
            paren -= 1;
        } else if paren == 0 && b == b':' && byte(text, j + 1) != Some(b'=') {
            colon = Some(j);
            break;
        } else if paren == 0 && b == b'=' {
            break;
        }
        j += 1;
    }
    if let Some(colon) = colon {
        let key_end = trim_end_range(bytes, i, colon);
        if key_end > i {
            emit(out, base, i, key_end, "property");
        }
        emit(out, base, colon, colon + 1, "punctuation.delimiter");
        i = colon + 1;
    }
    while i < end {
        count_work(1);
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'#' {
            emit(out, base, i, end, "comment");
            return;
        }
        if b == b'$' {
            let v_end = make_variable_end(text, i, end);
            emit(out, base, i, v_end, "variable.special");
            i = v_end;
            continue;
        }
        if b == b'"' || b == b'\'' {
            let zero = quoted_end(text, i, b, false).min(end);
            emit(out, base, i, zero, "string");
            i = zero;
            continue;
        }
        if matches!(b, b'+' | b'?' | b':' | b'=') && byte(text, i + 1) == Some(b'=') {
            emit(out, base, i, i + 2, "operator");
            i += 2;
            continue;
        }
        if b == b'=' {
            emit(out, base, i, i + 1, "operator");
            i += 1;
            continue;
        }
        if b.is_ascii_digit() {
            let end_n = number_end(text, i);
            emit(out, base, i, end_n.min(end), "number");
            i = end_n.min(end);
            continue;
        }
        if is_ident_start(b) {
            let end_w = ident_end(text, i);
            let word = text.get(i..end_w).unwrap_or("");
            let (name, _) = classify(spec, word, Expect::None, false, false);
            emit(out, base, i, end_w, name);
            i = end_w;
            continue;
        }
        if let Some((name, end_p)) = punctuation(text, i, b) {
            emit(out, base, i, end_p.min(end), name);
            i = end_p.min(end);
            continue;
        }
        i = step(text, i);
    }
}

pub(crate) fn scan_make(spec: &Spec, text: &str, base: usize, out: &mut Vec<Token>, depth: u8) {
    let bytes = text.as_bytes();
    let mut pos = 0;
    while pos < text.len() {
        count_work(1);
        let end = line_end(text, pos);
        if bytes[pos] == b'\t' && depth < super::super::MAX_DEPTH {
            emit(out, base, pos, pos + 1, "punctuation.delimiter");
            if pos + 1 < end {
                scan_nested("bash", &text[pos + 1..end], base + pos + 1, out, depth);
            }
        } else {
            scan_make_line(spec, text, pos, end, base, out);
        }
        pos = if end < text.len() {
            end + 1
        } else {
            text.len()
        };
    }
}

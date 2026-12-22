use super::{next_nonspace_pos_within, trim_end_range};
use crate::kagan::review::syntax::tokenizer::languages::Spec;
use crate::kagan::review::syntax::tokenizer::lex::{
    Expect, MAX_DEPTH, Token, byte, classify, count_work, emit, ident_end, is_ident_start,
    line_end, number_end, punctuation, quoted_end, step,
};
use crate::kagan::review::syntax::tokenizer::scan_nested;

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
        pos = (end + 1).min(text.len());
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

fn make_target_colon(text: &str, start: usize, end: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, &b) in text.as_bytes().iter().enumerate().take(end).skip(start) {
        count_work(1);
        match b {
            b'#' => return None,
            b'$' if byte(text, i + 1) == Some(b'(') => depth += 1,
            b')' if depth > 0 => depth -= 1,
            b':' if depth == 0 && byte(text, i + 1) != Some(b'=') => return Some(i),
            b'=' if depth == 0 => return None,
            _ => {}
        }
    }
    None
}

fn make_token(
    spec: &Spec,
    text: &str,
    i: usize,
    end: usize,
    base: usize,
    out: &mut Vec<Token>,
) -> usize {
    let b = text.as_bytes()[i];
    let (name, stop) = match b {
        b'#' => ("comment", end),
        b'$' => ("variable.special", make_variable_end(text, i, end)),
        b'"' | b'\'' => ("string", quoted_end(text, i, b, false)),
        b'+' | b'?' | b':' | b'=' if byte(text, i + 1) == Some(b'=') => ("operator", i + 2),
        b'=' => ("operator", i + 1),
        _ if b.is_ascii_digit() => ("number", number_end(text, i)),
        _ if is_ident_start(b) => {
            let stop = ident_end(text, i);
            let word = text.get(i..stop).unwrap_or("");
            (classify(spec, word, Expect::None, false, false).0, stop)
        }
        _ => match punctuation(text, i, b) {
            Some(token) => token,
            None => return step(text, i),
        },
    };
    let stop = stop.min(end);
    emit(out, base, i, stop, name);
    stop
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
    let mut i = next_nonspace_pos_within(text, start, end);
    if let Some(colon) = make_target_colon(text, i, end) {
        emit(out, base, i, trim_end_range(bytes, i, colon), "property");
        emit(out, base, colon, colon + 1, "punctuation.delimiter");
        i = colon + 1;
    }
    while i < end {
        count_work(1);
        i = if bytes[i].is_ascii_whitespace() {
            i + 1
        } else {
            make_token(spec, text, i, end, base, out)
        };
    }
}

pub(crate) fn scan_make(spec: &Spec, text: &str, base: usize, out: &mut Vec<Token>, depth: u8) {
    let bytes = text.as_bytes();
    let mut pos = 0;
    while pos < text.len() {
        count_work(1);
        let end = line_end(text, pos);
        if bytes[pos] == b'\t' && depth < MAX_DEPTH {
            emit(out, base, pos, pos + 1, "punctuation.delimiter");
            if pos + 1 < end {
                scan_nested("bash", &text[pos + 1..end], base + pos + 1, out, depth);
            }
        } else {
            scan_make_line(spec, text, pos, end, base, out);
        }
        pos = (end + 1).min(text.len());
    }
}

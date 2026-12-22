use super::{next_nonspace_pos_within, trim_end_range};
use crate::kagan::review::syntax::tokenizer::languages::Spec;
use crate::kagan::review::syntax::tokenizer::lex::{
    Expect, Token, byte, classify, emit, ident_end, is_ident_start, line_end, next_nonspace_byte,
    number_end, punctuation_or_step, quoted_end, run_end, skip_trivia, starts, string_token,
    triple_quoted_end,
};

pub(crate) fn scan_json(spec: &Spec, text: &str, base: usize, out: &mut Vec<Token>) {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        i = skip_trivia(spec, text, i, base, out);
        if i >= bytes.len() {
            break;
        }
        let b = bytes[i];
        if b == b'"' {
            let end = quoted_end(text, i, b, false);
            let name = if next_nonspace_byte(text, end) == Some(b':') {
                "property"
            } else {
                "string"
            };
            emit(out, base, i, end, name);
            i = end;
            continue;
        }
        if b.is_ascii_digit()
            || (b == b'-' && byte(text, i + 1).is_some_and(|c| c.is_ascii_digit()))
        {
            let start = i;
            if b == b'-' {
                i += 1;
            }
            let end = number_end(text, i);
            emit(out, base, start, end, spec.number_token);
            i = end;
            continue;
        }
        if is_ident_start(b) {
            let end = ident_end(text, i);
            let word = text.get(i..end).unwrap_or("");
            let name = match word {
                "true" | "false" => "boolean",
                "null" => "constant.builtin",
                _ => "variable",
            };
            emit(out, base, i, end, name);
            i = end;
            continue;
        }
        i = punctuation_or_step(text, i, b, base, out);
    }
}

fn yaml_key_colon(text: &str, start: usize, end: usize) -> Option<usize> {
    let line = &text.as_bytes()[..end];
    let ends_key = |i: usize| {
        line.get(i) == Some(&b':') && line.get(i + 1).is_none_or(u8::is_ascii_whitespace)
    };
    if let Some(&quote @ (b'"' | b'\'')) = line.get(start) {
        let quoted = yaml_quoted_end(text, start, end, quote);
        let colon = run_end(line, quoted, |b| b == b' ');
        return ends_key(colon).then_some(colon);
    }
    let comment = |i: usize| line[i] == b'#' && i > start && line[i - 1].is_ascii_whitespace();
    (start..end)
        .take_while(|&i| !comment(i))
        .find(|&i| ends_key(i))
}

fn yaml_quoted_end(text: &str, start: usize, limit: usize, quote: u8) -> usize {
    let bytes = text.as_bytes();
    let mut i = start + 1;
    while i < limit {
        if bytes[i] == b'\\' && quote == b'"' {
            i = (i + 2).min(limit);
        } else if bytes[i] == quote {
            if quote == b'\'' && i + 1 < limit && bytes[i + 1] == b'\'' {
                i += 2;
            } else {
                return i + 1;
            }
        } else {
            i += 1;
        }
    }
    limit
}

fn yaml_scalar(spec: &Spec, text: &str, start: usize, end: usize) -> (&'static str, usize) {
    let line = &text.as_bytes()[..end];
    let word_end = ident_end(text, start);
    let word = text.get(start..word_end).unwrap_or("");
    if classify(spec, word, Expect::None, false, false).0 == "constant.builtin"
        && line
            .get(word_end)
            .is_none_or(|b| b.is_ascii_whitespace() || *b == b'#')
    {
        return ("constant.builtin", word_end);
    }
    let comment = (start + 1..end)
        .find(|&i| line[i] == b'#' && line[i - 1].is_ascii_whitespace())
        .unwrap_or(end);
    ("string", trim_end_range(line, start, comment))
}

fn yaml_token(spec: &Spec, text: &str, start: usize, end: usize) -> (&'static str, usize) {
    let line = &text.as_bytes()[..end];
    let next = start + 1;
    let alone = line.get(next).is_none_or(u8::is_ascii_whitespace);
    match line[start] {
        b'#' => ("comment", end),
        quote @ (b'"' | b'\'') => ("string", yaml_quoted_end(text, start, end, quote)),
        b'[' | b']' | b'{' | b'}' => ("punctuation.bracket", next),
        b',' => ("punctuation.delimiter", next),
        b'&' | b'*' => ("variable.special", ident_end(text, next)),
        b'!' => (
            "attribute",
            run_end(line, next, |b| !b.is_ascii_whitespace()),
        ),
        b'|' | b'>' if alone => ("operator", next),
        b'~' if alone => ("constant.builtin", next),
        b'0'..=b'9' => ("number", number_end(text, start).min(end)),
        b'-' if line.get(next).is_some_and(u8::is_ascii_digit) => {
            ("number", number_end(text, next).min(end))
        }
        _ => yaml_scalar(spec, text, start, end),
    }
}

fn scan_yaml_value(
    spec: &Spec,
    text: &str,
    start: usize,
    end: usize,
    base: usize,
    out: &mut Vec<Token>,
) {
    let mut i = start;
    loop {
        i = next_nonspace_pos_within(text, i, end);
        if i >= end {
            return;
        }
        let (name, stop) = yaml_token(spec, text, i, end);
        emit(out, base, i, stop, name);
        i = stop;
    }
}

fn scan_yaml_line(
    spec: &Spec,
    text: &str,
    start: usize,
    end: usize,
    base: usize,
    out: &mut Vec<Token>,
) {
    let bytes = text.as_bytes();
    let mut i = run_end(&bytes[..end], start, |b| matches!(b, b' ' | b'\t'));
    if i >= end {
        return;
    }
    if bytes[i] == b'#' {
        emit(out, base, i, end, "comment");
        return;
    }
    if (starts(text, i, "---") || starts(text, i, "...")) && i + 3 >= end {
        emit(out, base, i, i + 3, "punctuation.special");
        return;
    }
    if bytes[i] == b'-' && (i + 1 == end || bytes[i + 1] == b' ') {
        emit(out, base, i, i + 1, "punctuation.list_marker");
        i = run_end(&bytes[..end], i + 1, |b| b == b' ');
        if i >= end {
            return;
        }
    }
    if let Some(colon) = yaml_key_colon(text, i, end) {
        let key_end = trim_end_range(bytes, i, colon);
        if key_end > i {
            emit(out, base, i, key_end, "property");
        }
        emit(out, base, colon, colon + 1, "punctuation.delimiter");
        let value_start = next_nonspace_pos_within(text, colon + 1, end);
        scan_yaml_value(spec, text, value_start, end, base, out);
        return;
    }
    scan_yaml_value(spec, text, i, end, base, out);
}

pub(crate) fn scan_yaml(spec: &Spec, text: &str, base: usize, out: &mut Vec<Token>) {
    let mut pos = 0;
    while pos < text.len() {
        let end = line_end(text, pos);
        scan_yaml_line(spec, text, pos, end, base, out);
        pos = (end + 1).min(text.len());
    }
}

fn toml_header(text: &str, i: usize, base: usize, out: &mut Vec<Token>) -> usize {
    let bytes = text.as_bytes();
    let double = byte(text, i + 1) == Some(b'[');
    let open_len = if double { 2 } else { 1 };
    let name_start = i + open_len;
    let mut j = name_start;
    while j < bytes.len() && bytes[j] != b']' && bytes[j] != b'\n' {
        j += 1;
    }
    emit(out, base, i, name_start, "punctuation.bracket");
    let name_end = trim_end_range(bytes, name_start, j);
    if name_end > name_start {
        emit(out, base, name_start, name_end, "property");
    }
    let mut close_end = j;
    while close_end < bytes.len() && close_end < j + open_len && bytes[close_end] == b']' {
        close_end += 1;
    }
    if close_end > j {
        emit(out, base, j, close_end, "punctuation.bracket");
    }
    close_end
}

fn toml_line_head(text: &str, i: usize, base: usize, out: &mut Vec<Token>) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes[i] == b'[' {
        return Some(toml_header(text, i, base, out));
    }
    let equals = run_end(bytes, i, |b| !matches!(b, b'=' | b'#' | b'\n'));
    if bytes.get(equals) != Some(&b'=') {
        return None;
    }
    emit(out, base, i, trim_end_range(bytes, i, equals), "property");
    emit(out, base, equals, equals + 1, "operator");
    Some(equals + 1)
}

fn toml_token(spec: &Spec, text: &str, i: usize, base: usize, out: &mut Vec<Token>) -> usize {
    let (name, end) = match text.as_bytes()[i] {
        b'#' => ("comment", line_end(text, i)),
        quote @ (b'"' | b'\'') if starts(text, i, "\"\"\"") || starts(text, i, "'''") => {
            ("string", triple_quoted_end(text, i, quote))
        }
        quote @ (b'"' | b'\'') => return string_token(text, i, quote, base, out),
        b'=' => ("operator", i + 1),
        b'0'..=b'9' => ("number", number_end(text, i)),
        b if is_ident_start(b) => {
            let end = ident_end(text, i);
            let word = text.get(i..end).unwrap_or("");
            (classify(spec, word, Expect::None, false, false).0, end)
        }
        b => return punctuation_or_step(text, i, b, base, out),
    };
    emit(out, base, i, end, name);
    end
}

pub(crate) fn scan_toml(spec: &Spec, text: &str, base: usize, out: &mut Vec<Token>) {
    let mut i = 0;
    let mut line_start = true;
    while let Some(b) = byte(text, i) {
        if b.is_ascii_whitespace() {
            line_start |= b == b'\n';
            i += 1;
            continue;
        }
        let head = if line_start {
            toml_line_head(text, i, base, out)
        } else {
            None
        };
        i = head.unwrap_or_else(|| toml_token(spec, text, i, base, out));
        line_start = false;
    }
}

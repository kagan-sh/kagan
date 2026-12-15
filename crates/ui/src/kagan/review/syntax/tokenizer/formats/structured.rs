use super::super::languages::Spec;
use super::super::{
    Expect, Token, byte, classify, comment_end, emit, ident_end, is_ident_start, line_end,
    next_nonspace_byte, number_end, punctuation, quoted_end, starts, step, triple_quoted_end,
};
use super::{next_nonspace_pos_within, trim_end_range};

pub(crate) fn scan_json(spec: &Spec, text: &str, base: usize, out: &mut Vec<Token>) {
    let bytes = text.as_bytes();
    let mut i = 0;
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
        if let Some((name, end)) = punctuation(text, i, b) {
            emit(out, base, i, end, name);
            i = end;
            continue;
        }
        i = step(text, i);
    }
}

fn yaml_key_colon(text: &str, start: usize, end: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut j = start;
    if j < end && matches!(bytes[j], b'"' | b'\'') {
        let quote = bytes[j];
        j += 1;
        while j < end {
            if bytes[j] == b'\\' && quote == b'"' {
                j += 2;
                continue;
            }
            if bytes[j] == quote {
                if quote == b'\'' && j + 1 < end && bytes[j + 1] == b'\'' {
                    j += 2;
                    continue;
                }
                j += 1;
                break;
            }
            j += 1;
        }
        while j < end && bytes[j] == b' ' {
            j += 1;
        }
        if j < end && bytes[j] == b':' && (j + 1 == end || bytes[j + 1].is_ascii_whitespace()) {
            return Some(j);
        }
        return None;
    }
    while j < end {
        if bytes[j] == b'#' && j > start && bytes[j - 1].is_ascii_whitespace() {
            return None;
        }
        if bytes[j] == b':' && (j + 1 == end || bytes[j + 1].is_ascii_whitespace()) {
            return Some(j);
        }
        j += 1;
    }
    None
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

fn scan_yaml_value(
    spec: &Spec,
    text: &str,
    start: usize,
    end: usize,
    base: usize,
    out: &mut Vec<Token>,
) {
    let bytes = text.as_bytes();
    let mut i = start;
    while i < end {
        let b = bytes[i];
        if b == b' ' || b == b'\t' {
            i += 1;
            continue;
        }
        if b == b'#' {
            emit(out, base, i, end, "comment");
            return;
        }
        if b == b'"' || b == b'\'' {
            let qend = yaml_quoted_end(text, i, end, b);
            emit(out, base, i, qend, "string");
            i = qend;
            continue;
        }
        if matches!(b, b'[' | b']' | b'{' | b'}') {
            emit(out, base, i, i + 1, "punctuation.bracket");
            i += 1;
            continue;
        }
        if b == b',' {
            emit(out, base, i, i + 1, "punctuation.delimiter");
            i += 1;
            continue;
        }
        if b == b'&' || b == b'*' {
            let v_end = ident_end(text, i + 1);
            emit(out, base, i, v_end.max(i + 1), "variable.special");
            i = v_end.max(i + 1);
            continue;
        }
        if b == b'!' {
            let mut j = i + 1;
            while j < end && !bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            emit(out, base, i, j, "attribute");
            i = j;
            continue;
        }
        if (b == b'|' || b == b'>') && (i + 1 == end || bytes[i + 1].is_ascii_whitespace()) {
            emit(out, base, i, i + 1, "operator");
            i += 1;
            continue;
        }
        if b.is_ascii_digit()
            || (b == b'-' && i + 1 < end && byte(text, i + 1).is_some_and(|c| c.is_ascii_digit()))
        {
            let n_start = i;
            if b == b'-' {
                i += 1;
            }
            let n_end = number_end(text, i);
            emit(out, base, n_start, n_end.min(end), "number");
            i = n_end.min(end);
            continue;
        }
        if b == b'~' && (i + 1 == end || bytes[i + 1].is_ascii_whitespace()) {
            emit(out, base, i, i + 1, "constant.builtin");
            i += 1;
            continue;
        }
        if is_ident_start(b) {
            let w_end = ident_end(text, i);
            let word = text.get(i..w_end).unwrap_or("");
            let name = classify(spec, word, Expect::None, false, false).0;
            if name == "constant.builtin"
                && (w_end == end || bytes[w_end].is_ascii_whitespace() || bytes[w_end] == b'#')
            {
                emit(out, base, i, w_end, name);
                i = w_end;
                continue;
            }
        }
        let mut j = i;
        while j < end && !(bytes[j] == b'#' && j > i && bytes[j - 1].is_ascii_whitespace()) {
            j += 1;
        }
        let v_end = trim_end_range(bytes, i, j);
        if v_end > i {
            emit(out, base, i, v_end, "string");
            i = v_end;
        } else {
            i = j;
        }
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
    let mut i = start;
    while i < end && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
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
        i += 1;
        while i < end && bytes[i] == b' ' {
            i += 1;
        }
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
        pos = if end < text.len() {
            end + 1
        } else {
            text.len()
        };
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

pub(crate) fn scan_toml(spec: &Spec, text: &str, base: usize, out: &mut Vec<Token>) {
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut line_start = true;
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
        if b == b'#' {
            let end = line_end(text, i);
            emit(out, base, i, end, "comment");
            i = end;
            line_start = false;
            continue;
        }
        if line_start && b == b'[' {
            i = toml_header(text, i, base, out);
            line_start = false;
            continue;
        }
        if line_start {
            let mut j = i;
            while j < bytes.len() && !matches!(bytes[j], b'=' | b'#' | b'\n') {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'=' {
                let key_end = trim_end_range(bytes, i, j);
                if key_end > i {
                    emit(out, base, i, key_end, "property");
                }
                emit(out, base, j, j + 1, "operator");
                i = j + 1;
                line_start = false;
                continue;
            }
            line_start = false;
        }
        if starts(text, i, "\"\"\"") || starts(text, i, "'''") {
            let quote = bytes[i];
            let end = triple_quoted_end(text, i, quote);
            emit(out, base, i, end, "string");
            i = end;
            continue;
        }
        if b == b'"' || b == b'\'' {
            let end = quoted_end(text, i, b, false);
            emit(out, base, i, end, "string");
            i = end;
            continue;
        }
        if b == b'=' {
            emit(out, base, i, i + 1, "operator");
            i += 1;
            continue;
        }
        if b.is_ascii_digit() {
            let end = number_end(text, i);
            emit(out, base, i, end, "number");
            i = end;
            continue;
        }
        if is_ident_start(b) {
            let end = ident_end(text, i);
            let word = text.get(i..end).unwrap_or("");
            let name = classify(spec, word, Expect::None, false, false).0;
            emit(out, base, i, end, name);
            i = end;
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

use super::super::languages::Spec;
use super::{
    Expect, Token, block_comment_end, byte, classify, comment_end, doubling_quote_end, emit,
    ident_end, is_ident_start, line_end, next_nonspace_byte, number_end, punctuation, quoted_end,
    starts, step, triple_quoted_end,
};

fn python_prefix(word: &str) -> bool {
    !word.is_empty()
        && word.len() <= 2
        && word
            .bytes()
            .all(|b| matches!(b, b'r' | b'R' | b'b' | b'B' | b'f' | b'F' | b'u' | b'U'))
}

fn triple_at(text: &str, start: usize, quote: u8) -> bool {
    byte(text, start + 1) == Some(quote) && byte(text, start + 2) == Some(quote)
}

pub(super) fn scan_python(spec: &Spec, text: &str, base: usize, out: &mut Vec<Token>) {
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
        if b == b'#' {
            let end = line_end(text, i);
            emit(out, base, i, end, "comment");
            i = end;
            continue;
        }
        if (b == b'"' || b == b'\'') && triple_at(text, i, b) {
            let end = triple_quoted_end(text, i, b);
            emit(out, base, i, end, "string");
            i = end;
            expect = Expect::None;
            after_dot = false;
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
        if b == b'@' {
            let end = ident_end(text, i + 1);
            if end > i + 1 {
                emit(out, base, i, end, "attribute");
                i = end;
                after_dot = false;
                continue;
            }
        }
        if b.is_ascii_digit() {
            let end = number_end(text, i);
            emit(out, base, i, end, "number");
            i = end;
            expect = Expect::None;
            after_dot = false;
            continue;
        }
        if is_ident_start(b) {
            let end = ident_end(text, i);
            let word = text.get(i..end).unwrap_or("");
            if end < bytes.len() && matches!(bytes[end], b'"' | b'\'') && python_prefix(word) {
                let quote = bytes[end];
                let quote_end = if triple_at(text, end, quote) {
                    triple_quoted_end(text, end, quote)
                } else {
                    quoted_end(text, end, quote, false)
                };
                emit(out, base, i, quote_end, "string");
                i = quote_end;
                expect = Expect::None;
                after_dot = false;
                continue;
            }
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
            after_dot = b == b'.';
            expect = Expect::None;
            i = end;
            continue;
        }
        i = step(text, i);
    }
}

fn shell_single_end(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\'' {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

fn shell_variable_end(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let Some(&next) = bytes.get(start + 1) else {
        return start + 1;
    };
    if next == b'{' {
        return text
            .get(start + 2..)
            .and_then(|rest| rest.find('}'))
            .map_or(text.len(), |offset| start + 2 + offset + 1);
    }
    if next == b'(' {
        return start + 2;
    }
    if matches!(next, b'#' | b'?' | b'@' | b'*' | b'$' | b'!' | b'-') || next.is_ascii_digit() {
        return start + 2;
    }
    if is_ident_start(next) {
        return ident_end(text, start + 1);
    }
    start + 1
}

fn shell_comment_start(text: &str, i: usize) -> bool {
    if i == 0 {
        return true;
    }
    let prev = text.as_bytes()[i - 1];
    prev.is_ascii_whitespace() || matches!(prev, b';' | b'|' | b'&' | b'(' | b')' | b'{' | b'}')
}

pub(super) fn scan_shell(spec: &Spec, text: &str, base: usize, out: &mut Vec<Token>) {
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
        if b == b'#' && shell_comment_start(text, i) {
            let end = line_end(text, i);
            emit(out, base, i, end, "comment");
            i = end;
            continue;
        }
        if b == b'\'' {
            let end = shell_single_end(text, i);
            emit(out, base, i, end, "string");
            i = end;
            expect = Expect::None;
            after_dot = false;
            continue;
        }
        if b == b'"' || b == b'`' {
            let end = quoted_end(text, i, b, true);
            emit(out, base, i, end, "string");
            i = end;
            expect = Expect::None;
            after_dot = false;
            continue;
        }
        if b == b'$' {
            let end = shell_variable_end(text, i);
            emit(out, base, i, end, "variable.special");
            i = end;
            after_dot = false;
            continue;
        }
        if b.is_ascii_digit() {
            let end = number_end(text, i);
            emit(out, base, i, end, "number");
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
            after_dot = b == b'.';
            expect = Expect::None;
            i = end;
            continue;
        }
        i = step(text, i);
    }
}

pub(super) fn scan_ruby(spec: &Spec, text: &str, base: usize, out: &mut Vec<Token>) {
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
        if b == b'#' {
            let end = line_end(text, i);
            emit(out, base, i, end, "comment");
            i = end;
            continue;
        }
        if starts(text, i, "=begin") && (i == 0 || bytes[i - 1] == b'\n') {
            let end = text
                .get(i + 6..)
                .and_then(|rest| rest.find("\n=end"))
                .map_or(text.len(), |offset| line_end(text, i + 6 + offset + 1));
            emit(out, base, i, end, "comment");
            i = end;
            continue;
        }
        if b == b'"' || b == b'\'' || b == b'`' {
            let end = quoted_end(text, i, b, true);
            emit(out, base, i, end, "string");
            i = end;
            expect = Expect::None;
            after_dot = false;
            continue;
        }
        if b == b':'
            && byte(text, i + 1).is_some_and(is_ident_start)
            && byte(text, i + 1) != Some(b':')
        {
            let end = ident_end(text, i + 1);
            emit(out, base, i, end, "string.special.symbol");
            i = end;
            after_dot = false;
            continue;
        }
        if b == b'@' || b == b'$' {
            let mut start = i + 1;
            if b == b'@' && byte(text, start) == Some(b'@') {
                start += 1;
            }
            let end = if byte(text, start).is_some_and(is_ident_start) {
                ident_end(text, start)
            } else {
                step(text, start)
            };
            emit(out, base, i, end, "variable.special");
            i = end;
            after_dot = false;
            continue;
        }
        if b.is_ascii_digit() {
            let end = number_end(text, i);
            emit(out, base, i, end, "number");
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
            after_dot = b == b'.';
            expect = Expect::None;
            i = end;
            continue;
        }
        i = step(text, i);
    }
}

pub(super) fn scan_elixir(spec: &Spec, text: &str, base: usize, out: &mut Vec<Token>) {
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
        if b == b'#' {
            let end = line_end(text, i);
            emit(out, base, i, end, "comment");
            i = end;
            continue;
        }
        if b == b'"' && triple_at(text, i, b'"') {
            let end = triple_quoted_end(text, i, b'"');
            emit(out, base, i, end, "string");
            i = end;
            expect = Expect::None;
            after_dot = false;
            continue;
        }
        if b == b'"' || b == b'\'' {
            let end = quoted_end(text, i, b, true);
            emit(out, base, i, end, "string");
            i = end;
            expect = Expect::None;
            after_dot = false;
            continue;
        }
        if b == b':' && byte(text, i + 1).is_some_and(is_ident_start) {
            let end = ident_end(text, i + 1);
            emit(out, base, i, end, "string.special.symbol");
            i = end;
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
        if b.is_ascii_digit() {
            let end = number_end(text, i);
            emit(out, base, i, end, "number");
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
            after_dot = b == b'.';
            expect = Expect::None;
            i = end;
            continue;
        }
        i = step(text, i);
    }
}

pub(super) fn scan_lua(spec: &Spec, text: &str, base: usize, out: &mut Vec<Token>) {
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
        if starts(text, i, "--") {
            let end = if let Some((_, close)) = spec.block_comment {
                if starts(text, i, "--[[") {
                    block_comment_end(text, i, "--[[", close)
                } else {
                    line_end(text, i)
                }
            } else {
                line_end(text, i)
            };
            emit(out, base, i, end, "comment");
            i = end;
            continue;
        }
        if starts(text, i, "[[") {
            let end = text
                .get(i + 2..)
                .and_then(|rest| rest.find("]]"))
                .map_or(text.len(), |offset| i + 2 + offset + 2);
            emit(out, base, i, end, "string");
            i = end;
            expect = Expect::None;
            after_dot = false;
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
        if b == b'.' && byte(text, i + 1) == Some(b'.') {
            let end = if byte(text, i + 2) == Some(b'.') {
                i + 3
            } else {
                i + 2
            };
            emit(out, base, i, end, "operator");
            i = end;
            expect = Expect::None;
            after_dot = false;
            continue;
        }
        if b.is_ascii_digit() {
            let end = number_end(text, i);
            emit(out, base, i, end, "number");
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
            after_dot = b == b'.';
            expect = Expect::None;
            i = end;
            continue;
        }
        i = step(text, i);
    }
}

pub(super) fn scan_sql(spec: &Spec, text: &str, base: usize, out: &mut Vec<Token>) {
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
        if b == b'\'' {
            let end = doubling_quote_end(text, i, b'\'');
            emit(out, base, i, end, "string");
            i = end;
            expect = Expect::None;
            after_dot = false;
            continue;
        }
        if b == b'"' || b == b'`' {
            let end = doubling_quote_end(text, i, b);
            emit(out, base, i, end, "property");
            i = end;
            expect = Expect::None;
            after_dot = false;
            continue;
        }
        if b.is_ascii_digit() {
            let end = number_end(text, i);
            emit(out, base, i, end, "number");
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
            after_dot = b == b'.';
            expect = Expect::None;
            i = end;
            continue;
        }
        i = step(text, i);
    }
}

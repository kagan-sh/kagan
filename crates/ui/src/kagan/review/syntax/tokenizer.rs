use std::ops::Range;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};

use super::languages::{self, Family, IdentStyle, KeywordMatch, Spec};

mod code;
mod formats;
mod js;
mod scripts;

pub(super) type Token = (Range<usize>, &'static str);

const MAX_DEPTH: u8 = 3;
pub(super) const MAX_SOURCE: usize = 1 << 20;

#[cfg(test)]
static WORK: AtomicUsize = AtomicUsize::new(0);

pub(super) fn count_work(steps: usize) {
    #[cfg(test)]
    WORK.fetch_add(steps, Ordering::Relaxed);
    #[cfg(not(test))]
    let _ = steps;
}

#[cfg(test)]
pub(super) fn highlight_work(language: &str, source: &str) -> (Vec<Token>, usize) {
    WORK.store(0, Ordering::Relaxed);
    let tokens = highlight(language, source);
    (tokens, WORK.load(Ordering::Relaxed))
}

pub(super) fn highlight(language: &str, source: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    if source.len() > MAX_SOURCE {
        return tokens;
    }
    if let Some(spec) = languages::spec(language) {
        scan(&spec, source, 0, &mut tokens, 0);
    }
    tokens
}

fn scan(spec: &Spec, text: &str, base: usize, out: &mut Vec<Token>, depth: u8) {
    if depth > MAX_DEPTH || text.is_empty() {
        return;
    }
    match spec.family {
        Family::Code | Family::Rust | Family::Js => code::scan_code(spec, text, base, out),
        Family::Python
        | Family::Shell
        | Family::Ruby
        | Family::Elixir
        | Family::Lua
        | Family::Sql => scripts::scan_script(spec, text, base, out),
        Family::Json => formats::scan_json(spec, text, base, out),
        Family::Yaml => formats::scan_yaml(spec, text, base, out),
        Family::Toml => formats::scan_toml(spec, text, base, out),
        Family::Markdown => formats::scan_markdown(text, base, out, depth),
        Family::Html => formats::scan_html(text, base, out, depth),
        Family::Css => formats::scan_css(spec, text, base, out),
        Family::Diff => formats::scan_diff(text, base, out),
        Family::Make => formats::scan_make(spec, text, base, out, depth),
    }
}

pub(super) fn scan_nested(
    language: &str,
    text: &str,
    base: usize,
    out: &mut Vec<Token>,
    depth: u8,
) {
    if let Some(spec) = languages::spec(language) {
        scan(&spec, text, base, out, depth + 1);
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Expect {
    #[default]
    None,
    Function,
    Type,
}

pub(super) fn emit(
    out: &mut Vec<Token>,
    base: usize,
    start: usize,
    end: usize,
    name: &'static str,
) {
    if start < end {
        out.push((base + start..base + end, name));
    }
}

#[derive(Default)]
pub(super) struct State {
    pub(super) expect: Expect,
    pub(super) after_dot: bool,
}

pub(super) fn value(
    out: &mut Vec<Token>,
    base: usize,
    start: usize,
    end: usize,
    name: &'static str,
    state: &mut State,
) {
    emit(out, base, start, end, name);
    *state = State::default();
}

pub(super) fn binding(
    out: &mut Vec<Token>,
    base: usize,
    start: usize,
    end: usize,
    name: &'static str,
    state: &mut State,
) {
    emit(out, base, start, end, name);
    state.after_dot = false;
}

pub(super) fn step(text: &str, i: usize) -> usize {
    count_work(1);
    let bytes = text.as_bytes();
    let Some(&b) = bytes.get(i) else {
        return i;
    };
    if b < 0x80 {
        return i + 1;
    }
    i + text
        .get(i..)
        .and_then(|s| s.chars().next())
        .map_or(1, char::len_utf8)
}

pub(super) fn starts(text: &str, i: usize, needle: &str) -> bool {
    count_work(1);
    text.as_bytes()
        .get(i..)
        .is_some_and(|rest| rest.starts_with(needle.as_bytes()))
}

pub(super) fn byte(text: &str, i: usize) -> Option<u8> {
    text.as_bytes().get(i).copied()
}

pub(super) fn line_end(text: &str, start: usize) -> usize {
    if let Some(offset) = text.get(start..).and_then(|rest| rest.find('\n')) {
        count_work(offset + 1);
        start + offset
    } else {
        count_work(text.len().saturating_sub(start));
        text.len()
    }
}

pub(super) fn next_nonspace_byte(text: &str, start: usize) -> Option<u8> {
    let bytes = text.as_bytes();
    let mut i = start;
    while let Some(&b) = bytes.get(i) {
        count_work(1);
        if b.is_ascii_whitespace() {
            i += 1;
        } else {
            return Some(b);
        }
    }
    None
}

pub(super) fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

pub(super) fn ident_end(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = start;
    while let Some(&b) = bytes.get(i) {
        if b.is_ascii_alphanumeric() || b == b'_' {
            i += 1;
        } else if b >= 0x80 {
            i = step(text, i);
        } else {
            break;
        }
    }
    i
}

pub(super) fn run_end(bytes: &[u8], start: usize, keep: impl Fn(u8) -> bool) -> usize {
    start + bytes.iter().skip(start).take_while(|b| keep(**b)).count()
}

pub(super) fn number_end(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let digits_end = |from| run_end(bytes, from, |b| b.is_ascii_digit() || b == b'_');
    let digit_at = |i: usize| bytes.get(i).is_some_and(u8::is_ascii_digit);
    let mut end = digits_end(start);
    if byte(text, start) == Some(b'0')
        && matches!(
            byte(text, start + 1),
            Some(b'x' | b'X' | b'b' | b'B' | b'o' | b'O')
        )
    {
        end = run_end(bytes, start + 2, |b| b.is_ascii_hexdigit() || b == b'_');
    } else {
        if byte(text, end) == Some(b'.') && digit_at(end + 1) {
            end = digits_end(end + 1);
        }
        if matches!(byte(text, end), Some(b'e' | b'E')) {
            let signed = matches!(byte(text, end + 1), Some(b'+' | b'-'));
            let exponent = end + 1 + usize::from(signed);
            if digit_at(exponent) {
                end = digits_end(exponent);
            }
        }
    }
    run_end(bytes, end, |b| b.is_ascii_alphanumeric() || b == b'_')
}

pub(super) fn quoted_end(text: &str, start: usize, quote: u8, multiline: bool) -> usize {
    let bytes = text.as_bytes();
    let mut i = start + 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            i = if i + 1 < bytes.len() {
                step(text, i + 1)
            } else {
                i + 1
            };
        } else if b == quote {
            return i + 1;
        } else if b == b'\n' && !multiline {
            return i;
        } else {
            i = step(text, i);
        }
    }
    bytes.len()
}

pub(super) fn triple_quoted_end(text: &str, start: usize, quote: u8) -> usize {
    let bytes = text.as_bytes();
    let mut i = start + 3;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = if i + 1 < bytes.len() {
                step(text, i + 1)
            } else {
                i + 1
            };
        } else if bytes
            .get(i..)
            .is_some_and(|rest| rest.starts_with(&[quote; 3]))
        {
            return i + 3;
        } else {
            i = step(text, i);
        }
    }
    bytes.len()
}

pub(super) fn doubling_quote_end(text: &str, start: usize, quote: u8) -> usize {
    let bytes = text.as_bytes();
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == quote {
            if bytes.get(i + 1) == Some(&quote) {
                i += 2;
            } else {
                return i + 1;
            }
        } else {
            i = step(text, i);
        }
    }
    bytes.len()
}

pub(super) fn block_comment_end(text: &str, start: usize, open: &str, close: &str) -> usize {
    let from = start + open.len();
    text.get(from..)
        .and_then(|rest| rest.find(close))
        .map_or(text.len(), |offset| from + offset + close.len())
}

pub(super) fn nested_end(text: &str, start: usize, open: &str, close: &str) -> usize {
    let mut i = start + open.len();
    let mut depth = 1usize;
    while i < text.len() {
        if starts(text, i, open) {
            depth += 1;
            i += open.len();
        } else if starts(text, i, close) {
            depth -= 1;
            if depth == 0 {
                return i + close.len();
            }
            i += close.len();
        } else {
            i = step(text, i);
        }
    }
    text.len()
}

pub(super) fn line_comment_end(text: &str, start: usize, markers: &[&str]) -> Option<usize> {
    markers
        .iter()
        .any(|marker| starts(text, start, marker))
        .then(|| line_end(text, start))
}

pub(super) fn comment_end(spec: &Spec, text: &str, start: usize) -> Option<usize> {
    if let Some(end) = line_comment_end(text, start, spec.line_comments) {
        return Some(end);
    }
    let (open, close) = spec.block_comment?;
    starts(text, start, open).then(|| block_comment_end(text, start, open, close))
}

pub(super) fn comment_token(
    spec: &Spec,
    text: &str,
    i: usize,
    base: usize,
    out: &mut Vec<Token>,
) -> Option<usize> {
    let end = comment_end(spec, text, i)?;
    emit(out, base, i, end, "comment");
    Some(end)
}

pub(super) fn tag_close(text: &str, i: usize, base: usize, out: &mut Vec<Token>) -> Option<usize> {
    let end = if starts(text, i, "/>") {
        i + 2
    } else if byte(text, i) == Some(b'>') {
        i + 1
    } else {
        return None;
    };
    emit(out, base, i, end, "punctuation.bracket");
    Some(end)
}

pub(super) fn skip_trivia(
    spec: &Spec,
    text: &str,
    mut i: usize,
    base: usize,
    out: &mut Vec<Token>,
) -> usize {
    while i < text.len() {
        let b = text.as_bytes()[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if let Some(end) = comment_token(spec, text, i, base, out) {
            i = end;
            continue;
        }
        break;
    }
    i
}

pub(super) fn string_token(
    text: &str,
    i: usize,
    quote: u8,
    base: usize,
    out: &mut Vec<Token>,
) -> usize {
    let end = quoted_end(text, i, quote, false);
    emit(out, base, i, end, "string");
    end
}

pub(super) fn punctuation_or_step(
    text: &str,
    i: usize,
    b: u8,
    base: usize,
    out: &mut Vec<Token>,
) -> usize {
    if let Some((name, end)) = punctuation(text, i, b) {
        emit(out, base, i, end, name);
        end
    } else {
        step(text, i)
    }
}

fn word_in(list: &[&str], word: &str) -> bool {
    list.binary_search_by(|item| (*item).cmp(word)).is_ok()
}

fn word_in_ci(list: &[&str], word: &str) -> bool {
    list.iter().any(|item| item.eq_ignore_ascii_case(word))
}

fn is_special_var(word: &str) -> bool {
    matches!(word, "Self" | "cls" | "self" | "super" | "this")
}

fn is_all_caps(word: &str) -> bool {
    word.len() > 1 && word.chars().any(char::is_uppercase) && !word.chars().any(char::is_lowercase)
}

fn keyword_expect(word: &str) -> Expect {
    match word {
        "fn" | "def" | "defdelegate" | "defguard" | "defguardp" | "defmacro" | "defmacrop"
        | "defp" | "func" | "fun" | "function" | "proc" | "rpc" | "sub" => Expect::Function,
        "class" | "defexception" | "defimpl" | "defmodule" | "defprotocol" | "enum" | "impl"
        | "interface" | "message" | "mod" | "module" | "namespace" | "object" | "protocol"
        | "record" | "service" | "struct" | "trait" | "type" => Expect::Type,
        _ => Expect::None,
    }
}

pub(super) fn classify(
    spec: &Spec,
    word: &str,
    expect: Expect,
    after_dot: bool,
    called: bool,
) -> (&'static str, Expect) {
    if expect == Expect::Function {
        return ("function", Expect::None);
    }
    if expect == Expect::Type {
        return ("type", Expect::None);
    }
    if is_special_var(word) {
        return ("variable.special", Expect::None);
    }
    let look = |list: &[&str]| {
        if spec.keyword_match == KeywordMatch::IgnoreCase {
            word_in_ci(list, word)
        } else {
            word_in(list, word)
        }
    };
    if look(spec.keywords) {
        let next = if spec.keyword_match == KeywordMatch::IgnoreCase {
            Expect::None
        } else {
            keyword_expect(word)
        };
        return ("keyword", next);
    }
    if look(spec.types) {
        return ("type", Expect::None);
    }
    if look(spec.constants) {
        return ("constant.builtin", Expect::None);
    }
    if look(spec.builtins) {
        return ("function", Expect::None);
    }
    if called {
        return ("function", Expect::None);
    }
    if after_dot {
        return ("property", Expect::None);
    }
    if spec.ident_style == IdentStyle::Pascal && word.chars().next().is_some_and(char::is_uppercase)
    {
        return ("type", Expect::None);
    }
    if is_all_caps(word) {
        return ("constant", Expect::None);
    }
    ("variable", Expect::None)
}

pub(super) fn punctuation(text: &str, i: usize, b: u8) -> Option<(&'static str, usize)> {
    match b {
        b'(' | b')' | b'[' | b']' | b'{' | b'}' => Some(("punctuation.bracket", i + 1)),
        b',' | b';' | b'.' => Some(("punctuation.delimiter", i + 1)),
        b':' => {
            if byte(text, i + 1) == Some(b':') {
                Some(("operator", i + 2))
            } else {
                Some(("punctuation.delimiter", i + 1))
            }
        }
        b'+' | b'-' | b'*' | b'/' | b'%' | b'=' | b'<' | b'>' | b'!' | b'&' | b'|' | b'^'
        | b'~' | b'?' => {
            let mut end = i + 1;
            while let Some(&next) = text.as_bytes().get(end) {
                if matches!(
                    next,
                    b'+' | b'-'
                        | b'*'
                        | b'/'
                        | b'%'
                        | b'='
                        | b'<'
                        | b'>'
                        | b'!'
                        | b'&'
                        | b'|'
                        | b'^'
                        | b'~'
                        | b'?'
                        | b'@'
                ) {
                    end += 1;
                } else {
                    break;
                }
            }
            Some(("operator", end))
        }
        b'@' => Some(("operator", i + 1)),
        _ => None,
    }
}

fn is_dot_token(text: &str, i: usize, b: u8) -> bool {
    b == b'.' || (b == b':' && byte(text, i + 1) == Some(b':'))
}

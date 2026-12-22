mod css;
mod markup;
mod structured;
mod tools;

use crate::kagan::review::syntax::tokenizer::lex::count_work;

pub(super) use css::scan_css;
pub(super) use markup::{scan_html, scan_markdown};
pub(super) use structured::{scan_json, scan_toml, scan_yaml};
pub(super) use tools::{scan_diff, scan_make};

fn prev_nonspace(text: &str, start: usize) -> Option<u8> {
    let bytes = text.as_bytes();
    let mut i = start;
    while i > 0 {
        i -= 1;
        let b = bytes[i];
        if !b.is_ascii_whitespace() {
            return Some(b);
        }
    }
    None
}

fn trim_end_range(bytes: &[u8], start: usize, end: usize) -> usize {
    let mut end = end;
    while end > start && bytes[end - 1].is_ascii_whitespace() {
        count_work(1);
        end -= 1;
    }
    end
}

fn next_nonspace_pos_within(text: &str, start: usize, end: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = start;
    while i < end && bytes[i].is_ascii_whitespace() {
        count_work(1);
        i += 1;
    }
    i
}

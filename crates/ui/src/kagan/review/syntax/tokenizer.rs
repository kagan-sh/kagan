#[cfg(test)]
use crate::kagan::review::syntax::tokenizer::lex::WORK;
use crate::kagan::review::syntax::tokenizer::lex::{MAX_DEPTH, Nested, Token};
#[cfg(test)]
use std::sync::atomic::Ordering;

use super::languages::{self, Family, Spec};

mod code;
mod formats;
mod js;
mod lex;
mod scripts;

pub(super) const MAX_SOURCE: usize = 1 << 20;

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
    let nested: Nested<'_> = &|language, text, base, out| {
        if let Some(spec) = languages::spec(language) {
            scan(&spec, text, base, out, depth + 1);
        }
    };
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
        Family::Markdown => formats::scan_markdown(text, base, out, nested),
        Family::Html => formats::scan_html(text, base, out, nested),
        Family::Css => formats::scan_css(spec, text, base, out),
        Family::Diff => formats::scan_diff(text, base, out),
        Family::Make => {
            let recipe: Option<Nested<'_>> = (depth < MAX_DEPTH).then_some(nested);
            formats::scan_make(spec, text, base, out, recipe);
        }
    }
}

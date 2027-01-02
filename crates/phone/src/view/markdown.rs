use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::ops::Range;
use std::sync::Arc;

use gpui::{
    AnyElement, App, ClipboardItem, ElementId, FontStyle, FontWeight, HighlightStyle,
    InteractiveElement as _, InteractiveText, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, StyledText, UnderlineStyle, div, px,
};
use kg_kit::component::{ActiveTheme as _, IconName, h_flex, v_flex};
use kg_ui_shared::design::radius;
use kg_ui_shared::theme::{TypeScale as _, added, type_mono};
use kg_ui_shared::ui_observe::UiObserveExt as _;
use kg_ui_shared::ui_registry::Facts;

use super::widgets::{PhoneExt as _, icon, truncate_block};

const MAX_CACHE_ENTRIES: usize = 512;

pub type CopyHandler = Arc<dyn Fn(String, &mut App) + 'static>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MdBlock {
    Heading { level: u8, text: String },
    CodeBlock { lang: Option<String>, code: String },
    Bullet(String),
    Numbered { marker: String, text: String },
    Quote(String),
    Rule,
    Paragraph(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineStyle {
    Bold,
    Italic,
    Code,
    Link,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedInline {
    pub plain: String,
    pub spans: Vec<(Range<usize>, InlineStyle)>,
    pub links: Vec<(Range<usize>, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParsedBlock {
    Heading {
        level: u8,
        inline: ParsedInline,
    },
    CodeBlock {
        lang: Option<String>,
        code: String,
    },
    Bullet(ParsedInline),
    Numbered {
        marker: String,
        inline: ParsedInline,
    },
    Quote(ParsedInline),
    Rule,
    Paragraph(ParsedInline),
}

struct CachedMarkdown {
    hash: u64,
    blocks: Arc<Vec<ParsedBlock>>,
}

struct CachedToolPreview {
    hash: u64,
    entries: Arc<Vec<(String, String)>>,
}

thread_local! {
    static MARKDOWN_CACHE: RefCell<HashMap<(u64, usize), CachedMarkdown>> =
        RefCell::new(HashMap::new());
    static TOOL_PREVIEW_CACHE: RefCell<HashMap<(u64, usize), CachedToolPreview>> =
        RefCell::new(HashMap::new());
}

fn text_hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

#[must_use]
pub fn cached_markdown(row_id: u64, text: &str) -> Arc<Vec<ParsedBlock>> {
    let key = (row_id, text.len());
    let hash = text_hash(text);
    if let Some(hit) = MARKDOWN_CACHE.with(|cache| {
        cache
            .borrow()
            .get(&key)
            .filter(|entry| entry.hash == hash)
            .map(|entry| Arc::clone(&entry.blocks))
    }) {
        return hit;
    }
    let parsed = Arc::new(parse_document(text));
    MARKDOWN_CACHE.with(|cache| {
        let mut map = cache.borrow_mut();
        if map.len() >= MAX_CACHE_ENTRIES {
            map.clear();
        }
        map.insert(
            key,
            CachedMarkdown {
                hash,
                blocks: Arc::clone(&parsed),
            },
        );
    });
    parsed
}

#[must_use]
pub fn parse_document(input: &str) -> Vec<ParsedBlock> {
    parse_blocks(input)
        .into_iter()
        .map(|block| match block {
            MdBlock::Heading { level, text } => ParsedBlock::Heading {
                level,
                inline: parse_inline_links(&text),
            },
            MdBlock::CodeBlock { lang, code } => ParsedBlock::CodeBlock { lang, code },
            MdBlock::Bullet(text) => ParsedBlock::Bullet(parse_inline_links(&text)),
            MdBlock::Numbered { marker, text } => ParsedBlock::Numbered {
                marker,
                inline: parse_inline_links(&text),
            },
            MdBlock::Quote(text) => ParsedBlock::Quote(parse_inline_links(&text)),
            MdBlock::Rule => ParsedBlock::Rule,
            MdBlock::Paragraph(text) => ParsedBlock::Paragraph(parse_inline_links(&text)),
        })
        .collect()
}

#[must_use]
pub fn parse_blocks(input: &str) -> Vec<MdBlock> {
    let mut blocks = Vec::new();
    let mut lines = input.lines().peekable();
    let mut para = Vec::new();

    let flush_para = |para: &mut Vec<&str>, blocks: &mut Vec<MdBlock>| {
        if !para.is_empty() {
            blocks.push(MdBlock::Paragraph(para.join("\n")));
            para.clear();
        }
    };

    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("```") {
            flush_para(&mut para, &mut blocks);
            let lang = rest.trim();
            let lang = (!lang.is_empty()).then(|| lang.to_owned());
            let mut code_lines = Vec::new();
            for code_line in lines.by_ref() {
                if code_line.trim().starts_with("```") {
                    break;
                }
                code_lines.push(code_line);
            }
            blocks.push(MdBlock::CodeBlock {
                lang,
                code: code_lines.join("\n"),
            });
            continue;
        }
        if trimmed.is_empty() {
            flush_para(&mut para, &mut blocks);
            continue;
        }
        if is_thematic_break(trimmed) {
            flush_para(&mut para, &mut blocks);
            blocks.push(MdBlock::Rule);
            continue;
        }
        if let Some((level, text)) = parse_heading(trimmed) {
            flush_para(&mut para, &mut blocks);
            blocks.push(MdBlock::Heading {
                level,
                text: text.to_owned(),
            });
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("• "))
        {
            flush_para(&mut para, &mut blocks);
            blocks.push(MdBlock::Bullet(rest.to_owned()));
            continue;
        }
        if let Some((marker, rest)) = parse_numbered(trimmed) {
            flush_para(&mut para, &mut blocks);
            blocks.push(MdBlock::Numbered {
                marker: marker.to_owned(),
                text: rest.to_owned(),
            });
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("> ") {
            flush_para(&mut para, &mut blocks);
            blocks.push(MdBlock::Quote(rest.to_owned()));
            continue;
        }
        para.push(line);
    }
    flush_para(&mut para, &mut blocks);
    blocks
}

fn is_thematic_break(line: &str) -> bool {
    let mut chars = line.chars().filter(|ch| !ch.is_whitespace());
    let Some(first) = chars.next() else {
        return false;
    };
    matches!(first, '-' | '*' | '_') && chars.clone().all(|ch| ch == first) && chars.count() >= 2
}

fn parse_heading(line: &str) -> Option<(u8, &str)> {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = line[hashes..].strip_prefix(' ')?;
    let text = rest.trim();
    (!text.is_empty()).then_some((u8::try_from(hashes).unwrap_or(6), text))
}

fn parse_numbered(line: &str) -> Option<(&str, &str)> {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 3 {
        return None;
    }
    let after = &line[digits..];
    let rest = after.strip_prefix(". ")?;
    Some((&line[..=digits], rest))
}

#[must_use]
pub fn parse_inline(text: &str) -> (String, Vec<(Range<usize>, InlineStyle)>) {
    let parsed = parse_inline_links(text);
    (parsed.plain, parsed.spans)
}

#[must_use]
pub fn parse_inline_links(text: &str) -> ParsedInline {
    let mut out = String::with_capacity(text.len());
    let mut spans = Vec::new();
    let mut links = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'`'
            && let Some(end) = text[i + 1..].find('`')
        {
            let content = &text[i + 1..i + 1 + end];
            if !content.is_empty() {
                let start = out.len();
                out.push_str(content);
                spans.push((start..out.len(), InlineStyle::Code));
                i += end + 2;
                continue;
            }
        }
        if bytes[i] == b'['
            && let Some((label, url, consumed)) = parse_md_link(&text[i..])
        {
            let start = out.len();
            out.push_str(label);
            let range = start..out.len();
            spans.push((range.clone(), InlineStyle::Link));
            links.push((range, url.to_owned()));
            i += consumed;
            continue;
        }
        if let Some((url, consumed)) = parse_bare_url(&text[i..]) {
            let start = out.len();
            out.push_str(url);
            let range = start..out.len();
            spans.push((range.clone(), InlineStyle::Link));
            links.push((range, url.to_owned()));
            i += consumed;
            continue;
        }
        if (text[i..].starts_with("**") || text[i..].starts_with("__"))
            && let Some(delim) = text.get(i..i + 2)
            && let Some(end) = text[i + 2..].find(delim)
        {
            let content = &text[i + 2..i + 2 + end];
            if !content.is_empty() {
                let start = out.len();
                out.push_str(content);
                spans.push((start..out.len(), InlineStyle::Bold));
                i += end + 4;
                continue;
            }
        }
        if bytes[i] == b'*'
            && !text[i..].starts_with("**")
            && let Some(end) = text[i + 1..].find('*')
        {
            let content = &text[i + 1..i + 1 + end];
            if !content.is_empty() && !content.starts_with(' ') && !content.ends_with(' ') {
                let start = out.len();
                out.push_str(content);
                spans.push((start..out.len(), InlineStyle::Italic));
                i += end + 2;
                continue;
            }
        }
        if let Some(ch) = text[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    ParsedInline {
        plain: out,
        spans,
        links,
    }
}

fn parse_md_link(slice: &str) -> Option<(&str, &str, usize)> {
    let rest = slice.strip_prefix('[')?;
    let close_bracket = rest.find(']')?;
    let label = &rest[..close_bracket];
    if label.is_empty() || label.contains('\n') {
        return None;
    }
    let after_bracket = rest[close_bracket + 1..].strip_prefix('(')?;
    let close_paren = after_bracket.find(')')?;
    let url = after_bracket[..close_paren].trim();
    if !is_http_url(url) {
        return None;
    }
    let consumed = 1 + close_bracket + 2 + close_paren + 1;
    Some((label, url, consumed))
}

fn parse_bare_url(slice: &str) -> Option<(&str, usize)> {
    if !is_http_url(slice) {
        return None;
    }
    let end = slice
        .find(|ch: char| ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '\''))
        .unwrap_or(slice.len());
    let mut trimmed = &slice[..end];
    while let Some(last) = trimmed.chars().next_back() {
        let strip = match last {
            '.' | ',' | ';' | ':' | '!' | '?' => true,
            ')' => trimmed.matches(')').count() > trimmed.matches('(').count(),
            ']' => trimmed.matches(']').count() > trimmed.matches('[').count(),
            _ => false,
        };
        if strip {
            trimmed = &trimmed[..trimmed.len() - last.len_utf8()];
        } else {
            break;
        }
    }
    let prefix_len = if trimmed.starts_with("https://") {
        8
    } else {
        7
    };
    if trimmed.len() <= prefix_len {
        return None;
    }
    Some((trimmed, trimmed.len()))
}

fn is_http_url(text: &str) -> bool {
    text.starts_with("https://") || text.starts_with("http://")
}

#[must_use]
pub fn format_tool_input_cached(
    row_id: u64,
    input: &serde_json::Value,
) -> Arc<Vec<(String, String)>> {
    let raw = input.to_string();
    let key = (row_id, raw.len());
    let hash = text_hash(&raw);
    if let Some(hit) = TOOL_PREVIEW_CACHE.with(|cache| {
        cache
            .borrow()
            .get(&key)
            .filter(|entry| entry.hash == hash)
            .map(|entry| Arc::clone(&entry.entries))
    }) {
        return hit;
    }
    let entries = Arc::new(format_tool_input(input));
    TOOL_PREVIEW_CACHE.with(|cache| {
        let mut map = cache.borrow_mut();
        if map.len() >= MAX_CACHE_ENTRIES {
            map.clear();
        }
        map.insert(
            key,
            CachedToolPreview {
                hash,
                entries: Arc::clone(&entries),
            },
        );
    });
    entries
}

#[must_use]
pub fn format_tool_input(input: &serde_json::Value) -> Vec<(String, String)> {
    const PRIORITY_KEYS: [(&str, &str); 14] = [
        ("CommandLine", "$"),
        ("command", "$"),
        ("cmd", "$"),
        ("Cwd", "cwd"),
        ("cwd", "cwd"),
        ("TargetFile", "path"),
        ("AbsolutePath", "path"),
        ("DirectoryPath", "dir"),
        ("file_path", "path"),
        ("path", "path"),
        ("Query", "query"),
        ("query", "query"),
        ("pattern", "pattern"),
        ("url", "url"),
    ];
    let Some(map) = input.as_object() else {
        let text = match input {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        let clean = truncate_block(&text, 320);
        return if clean.is_empty() {
            Vec::new()
        } else {
            vec![("input".to_owned(), clean)]
        };
    };
    let mut rows = Vec::new();
    let mut seen = Vec::new();
    for (key, label) in PRIORITY_KEYS {
        if let Some(val) = map.get(key)
            && let Some(formatted) = format_json_scalar(val, 280)
        {
            rows.push((label.to_owned(), formatted));
            seen.push(key);
        }
    }
    if rows.is_empty() {
        for (key, val) in map {
            if rows.len() >= 6 {
                break;
            }
            if !seen.contains(&key.as_str())
                && let Some(formatted) = format_json_scalar(val, 180)
            {
                rows.push((key.clone(), formatted));
            }
        }
    }
    rows
}

fn format_json_scalar(value: &serde_json::Value, max_chars: usize) -> Option<String> {
    let raw = match value {
        serde_json::Value::Null => return None,
        serde_json::Value::String(s) => s.trim().to_owned(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Array(items) if items.is_empty() => return None,
        serde_json::Value::Array(items) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .collect::<Vec<_>>()
            .join(" "),
        serde_json::Value::Object(obj) if obj.is_empty() => return None,
        serde_json::Value::Object(_) => value.to_string(),
    };
    let cleaned = truncate_block(&raw, max_chars);
    (!cleaned.is_empty()).then_some(cleaned)
}

fn render_inline(id: String, inline: &ParsedInline, cx: &App) -> AnyElement {
    let code_bg = cx.theme().secondary;
    let link_color = cx.theme().action;
    let styled = if inline.spans.is_empty() {
        StyledText::new(inline.plain.clone())
    } else {
        let highlights: Vec<(Range<usize>, HighlightStyle)> = inline
            .spans
            .iter()
            .map(|(range, style)| {
                let hl = match style {
                    InlineStyle::Bold => HighlightStyle {
                        font_weight: Some(FontWeight::SEMIBOLD),
                        ..Default::default()
                    },
                    InlineStyle::Italic => HighlightStyle {
                        font_style: Some(FontStyle::Italic),
                        ..Default::default()
                    },
                    InlineStyle::Code => HighlightStyle {
                        background_color: Some(code_bg),
                        ..Default::default()
                    },
                    InlineStyle::Link => HighlightStyle {
                        color: Some(link_color),
                        underline: Some(UnderlineStyle {
                            thickness: px(1.0),
                            color: Some(link_color),
                            wavy: false,
                        }),
                        ..Default::default()
                    },
                };
                (range.clone(), hl)
            })
            .collect();
        StyledText::new(inline.plain.clone()).with_highlights(highlights)
    };
    if inline.links.is_empty() {
        return styled.into_any_element();
    }
    let ranges: Vec<Range<usize>> = inline.links.iter().map(|(r, _)| r.clone()).collect();
    let urls: Vec<String> = inline.links.iter().map(|(_, u)| u.clone()).collect();
    InteractiveText::new(ElementId::Name(id.into()), styled)
        .on_click(ranges, move |index, _window, cx| {
            if let Some(url) = urls.get(index) {
                cx.open_url(url);
            }
        })
        .into_any_element()
}

pub fn render_markdown(
    row_id: u64,
    id_prefix: &str,
    text: &str,
    muted: bool,
    copied_id: Option<&str>,
    on_copy: &CopyHandler,
    cx: &App,
) -> AnyElement {
    let blocks = cached_markdown(row_id, text);
    let color = if muted {
        cx.theme().muted_foreground
    } else {
        cx.theme().foreground
    };
    v_flex()
        .w_full()
        .gap(px(8.0))
        .children(blocks.iter().enumerate().map(|(index, block)| {
            render_block(id_prefix, index, block, color, copied_id, on_copy, cx)
        }))
        .into_any_element()
}

fn render_block(
    id_prefix: &str,
    index: usize,
    block: &ParsedBlock,
    color: gpui::Hsla,
    copied_id: Option<&str>,
    on_copy: &CopyHandler,
    cx: &App,
) -> AnyElement {
    let text_id = format!("{id_prefix}-b-{index}");
    match block {
        ParsedBlock::Heading { level, inline } => {
            let size = match level {
                1 => px(19.0),
                2 => px(17.0),
                _ => px(15.0),
            };
            div()
                .w_full()
                .pt(px(if index == 0 { 0.0 } else { 4.0 }))
                .text_size(size)
                .strong()
                .text_color(color)
                .line()
                .child(render_inline(text_id, inline, cx))
                .into_any_element()
        }
        ParsedBlock::CodeBlock { lang, code } => render_code_block(
            id_prefix,
            index,
            lang.as_deref(),
            code,
            copied_id,
            on_copy,
            cx,
        ),
        ParsedBlock::Bullet(inline) => h_flex()
            .w_full()
            .items_start()
            .gap(px(8.0))
            .pl(px(4.0))
            .child(div().type_body(cx).dim(cx).line().child("•"))
            .child(
                div()
                    .grow()
                    .type_body(cx)
                    .text_color(color)
                    .line()
                    .child(render_inline(text_id, inline, cx)),
            )
            .into_any_element(),
        ParsedBlock::Numbered { marker, inline } => h_flex()
            .w_full()
            .items_start()
            .gap(px(8.0))
            .pl(px(2.0))
            .child(
                div()
                    .type_body(cx)
                    .dim(cx)
                    .strong()
                    .line()
                    .child(marker.clone()),
            )
            .child(
                div()
                    .grow()
                    .type_body(cx)
                    .text_color(color)
                    .line()
                    .child(render_inline(text_id, inline, cx)),
            )
            .into_any_element(),
        ParsedBlock::Quote(inline) => div()
            .w_full()
            .pl(px(12.0))
            .py(px(2.0))
            .border_l_2()
            .border_color(cx.theme().action.opacity(0.6))
            .type_body(cx)
            .dim(cx)
            .line()
            .child(render_inline(text_id, inline, cx))
            .into_any_element(),
        ParsedBlock::Rule => div()
            .w_full()
            .h(px(1.0))
            .my(px(4.0))
            .bg(cx.theme().border)
            .into_any_element(),
        ParsedBlock::Paragraph(inline) => div()
            .w_full()
            .type_body(cx)
            .text_color(color)
            .line()
            .child(render_inline(text_id, inline, cx))
            .into_any_element(),
    }
}

fn render_code_block(
    id_prefix: &str,
    index: usize,
    lang: Option<&str>,
    code: &str,
    copied_id: Option<&str>,
    on_copy: &CopyHandler,
    cx: &App,
) -> AnyElement {
    let on_copy = Arc::clone(on_copy);
    let copy_text = code.to_owned();
    let header_label = lang.unwrap_or("code").to_owned();
    let scroll_id = format!("{id_prefix}-code-{index}");
    let copy_id = format!("{id_prefix}-copy-{index}");
    let is_copied = copied_id == Some(copy_id.as_str());
    let copy_key = copy_id.clone();
    let copy_color = if is_copied {
        added(cx)
    } else {
        cx.theme().muted_foreground
    };
    v_flex()
        .w_full()
        .rounded(px(radius(cx)))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().muted)
        .overflow_hidden()
        .child(
            h_flex()
                .w_full()
                .px(px(12.0))
                .py(px(6.0))
                .items_center()
                .hair_b(cx)
                .child(div().grow().cap_dim(cx).strong().child(header_label))
                .child(
                    h_flex()
                        .id(ElementId::Name(copy_id.into()))
                        .px(px(8.0))
                        .py(px(4.0))
                        .gap(px(4.0))
                        .items_center()
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .ui_observe_as(Facts::button(if is_copied {
                            "Copied code"
                        } else {
                            "Copy code"
                        }))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                            on_copy(copy_key.clone(), cx);
                        })
                        .child(icon(
                            if is_copied {
                                IconName::Check
                            } else {
                                IconName::Copy
                            },
                            13.0,
                            copy_color,
                        ))
                        .child(
                            div()
                                .type_caption(cx)
                                .text_color(copy_color)
                                .child(if is_copied { "Copied" } else { "Copy" }),
                        ),
                ),
        )
        .child(
            div()
                .id(ElementId::Name(scroll_id.into()))
                .w_full()
                .overflow_x_scroll()
                .restrict_scroll_to_axis()
                .child(
                    div()
                        .min_w_full()
                        .px(px(12.0))
                        .py(px(10.0))
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_size(px(type_mono(cx)))
                        .whitespace_nowrap()
                        .ink(cx)
                        .line()
                        .child(code.to_owned()),
                ),
        )
        .into_any_element()
}

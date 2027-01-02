use std::ops::Range;

use gpui::{
    AnyElement, App, ClipboardItem, ElementId, FontStyle, FontWeight, HighlightStyle,
    InteractiveElement as _, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled, StyledText, div, px,
};
use kg_kit::component::{ActiveTheme as _, IconName, h_flex, v_flex};
use kg_ui_shared::design::radius;
use kg_ui_shared::theme::{TypeScale as _, type_mono};
use kg_ui_shared::ui_observe::UiObserveExt as _;
use kg_ui_shared::ui_registry::Facts;

use super::widgets::{PhoneExt as _, icon};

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
    let mut out = String::with_capacity(text.len());
    let mut spans = Vec::new();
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
    (out, spans)
}

fn styled_inline(text: &str, cx: &App) -> StyledText {
    let (plain, spans) = parse_inline(text);
    if spans.is_empty() {
        return StyledText::new(plain);
    }
    let code_bg = cx.theme().secondary;
    let highlights: Vec<(Range<usize>, HighlightStyle)> = spans
        .into_iter()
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
            };
            (range, hl)
        })
        .collect();
    StyledText::new(plain).with_highlights(highlights)
}

pub fn render_markdown(id_prefix: &str, text: &str, muted: bool, cx: &App) -> AnyElement {
    let blocks = parse_blocks(text);
    let color = if muted {
        cx.theme().muted_foreground
    } else {
        cx.theme().foreground
    };
    v_flex()
        .w_full()
        .gap(px(8.0))
        .children(
            blocks
                .into_iter()
                .enumerate()
                .map(|(index, block)| render_block(id_prefix, index, block, color, cx)),
        )
        .into_any_element()
}

fn render_block(
    id_prefix: &str,
    index: usize,
    block: MdBlock,
    color: gpui::Hsla,
    cx: &App,
) -> AnyElement {
    match block {
        MdBlock::Heading { level, text } => {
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
                .child(styled_inline(&text, cx))
                .into_any_element()
        }
        MdBlock::CodeBlock { lang, code } => render_code_block(id_prefix, index, lang, code, cx),
        MdBlock::Bullet(text) => h_flex()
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
                    .child(styled_inline(&text, cx)),
            )
            .into_any_element(),
        MdBlock::Numbered { marker, text } => h_flex()
            .w_full()
            .items_start()
            .gap(px(8.0))
            .pl(px(2.0))
            .child(div().type_body(cx).dim(cx).strong().line().child(marker))
            .child(
                div()
                    .grow()
                    .type_body(cx)
                    .text_color(color)
                    .line()
                    .child(styled_inline(&text, cx)),
            )
            .into_any_element(),
        MdBlock::Quote(text) => div()
            .w_full()
            .pl(px(12.0))
            .py(px(2.0))
            .border_l_2()
            .border_color(cx.theme().action.opacity(0.6))
            .type_body(cx)
            .dim(cx)
            .line()
            .child(styled_inline(&text, cx))
            .into_any_element(),
        MdBlock::Rule => div()
            .w_full()
            .h(px(1.0))
            .my(px(4.0))
            .bg(cx.theme().border)
            .into_any_element(),
        MdBlock::Paragraph(text) => div()
            .w_full()
            .type_body(cx)
            .text_color(color)
            .line()
            .child(styled_inline(&text, cx))
            .into_any_element(),
    }
}

fn render_code_block(
    id_prefix: &str,
    index: usize,
    lang: Option<String>,
    code: String,
    cx: &App,
) -> AnyElement {
    let copy_text = code.clone();
    let header_label = lang.unwrap_or_else(|| "code".to_owned());
    let scroll_id = format!("{id_prefix}-code-{index}");
    let copy_id = format!("{id_prefix}-copy-{index}");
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
                        .ui_observe_as(Facts::button("Copy code"))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                        })
                        .child(icon(IconName::Copy, 13.0, cx.theme().muted_foreground))
                        .child(div().cap_dim(cx).child("Copy")),
                ),
        )
        .child(
            div()
                .id(ElementId::Name(scroll_id.into()))
                .w_full()
                .overflow_x_scroll()
                .restrict_scroll_to_axis()
                .px(px(12.0))
                .py(px(10.0))
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(px(type_mono(cx)))
                .ink(cx)
                .line()
                .child(code),
        )
        .into_any_element()
}

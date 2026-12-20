pub(crate) use crate::theme::{
    FOCUS_WIDTH, SpaceScale, SpaceStep, TypeScale, control_height, disabled_ink, fixed,
    palette_tokens, radius, scrim, sky, space, terminal_ground, theme_summary, token_color,
};

pub(crate) mod alpha;
pub(crate) use alpha::FAINT;
mod button;
pub(crate) mod checkbox;
pub(crate) mod choice;
mod diamond;
mod field;
pub(crate) mod geometry;
mod icon_button;
pub(crate) mod kbd;
pub(crate) mod keycap;
pub(crate) mod motion;
pub(crate) mod note;
pub(crate) mod overlay;
mod page;
pub(crate) mod popover;
mod port;
mod row;
pub(crate) mod seal;
mod segmented;

pub(crate) use button::{Button, Height, quiet, quiet_as};
pub(crate) use checkbox::Checkbox;
pub(crate) use diamond::Diamond;
pub(crate) use field::{
    FORM_LABEL, Field, FieldNote, flush_body, flush_input, inline_form, search_field,
};

/// The one serif style: the display size in the bundled Instrument Serif italic. Its three product
/// callers are the welcome title, a page-filling `Empty` title, and kagan's name in About; the
/// gallery's Display sample demonstrates it.
pub(crate) fn display_serif(cx: &gpui::App) -> gpui::Div {
    use crate::theme::TypeScale as _;
    use gpui::Styled as _;
    let mut line = gpui::div()
        .type_display(cx)
        .font(crate::theme::serif_font());
    line.text_style().font_style = Some(gpui::FontStyle::Italic);
    line
}
pub(crate) use icon_button::IconButton;
pub(crate) use kbd::Kbd;
pub(crate) use keycap::{Keycap, Ring, keycaps};
pub(crate) use page::{Empty, PageClose, PageHeader};
pub(crate) use port::scroll_port;
pub(crate) use row::Row;
pub(crate) use seal::{Glyph, Seal};
pub(crate) use segmented::{Segment, Segmented};

pub(crate) fn activation_key(stroke: &gpui::Keystroke) -> bool {
    !stroke.modifiers.modified() && matches!(stroke.key.as_str(), "enter" | "space")
}

/// The brand's own colour: the ember a theme names, never the kit's `accent` role, which is the
/// `raised` swatch.
pub(crate) fn brand(cx: &gpui::App) -> gpui::Hsla {
    token_color(palette_tokens(cx).accent)
}

pub(crate) fn drawer_shadow(cx: &gpui::App) -> gpui::Hsla {
    let state = crate::theme::ThemeState::global(cx);
    let state = state.read(cx);
    let base = if state.mode == kg_kit::component::ThemeMode::Dark {
        state.palette.bg
    } else {
        state.palette.ink
    };
    token_color(base).opacity(alpha::DRAWER_SHADOW)
}

/// A control's own label at body size, so a kit button never falls back to its 14 pt `text_sm`.
pub(crate) fn control_label(text: impl Into<gpui::SharedString>, cx: &gpui::App) -> gpui::Div {
    use gpui::{ParentElement as _, Styled as _};
    gpui::div()
        .text_size(gpui::px(crate::theme::type_body(cx)))
        .child(text.into())
}

/// A one-line row in a menu or a layer.
pub(crate) const ROW_ONE_LINE: f32 = 28.;
/// A row that holds a name over its description.
pub(crate) const ROW_TWO_LINE: f32 = 44.;
/// The powers an approval card lists before it counts the rest.
pub(crate) const POWERS: usize = 5;

/// The chat's prose: one readable measure, and headings that never outrank the page title.
///
/// The kit's compatibility style can pin a heading's size but not its weight or the room around
/// it, so the prose style is built here from the same theme roles that style derives.
pub(crate) mod prose {
    use std::cell::RefCell;
    use std::time::Duration;

    use gpui::{
        App, ClipboardItem, ElementId, FontWeight, HighlightStyle, InteractiveElement as _,
        ParentElement as _, SharedString, StyleRefinement, Styled as _, div, px,
    };
    use kg_kit::base::{TextView, TextViewStyle};
    use kg_kit::component::ActiveTheme as _;
    use kg_kit::component::h_flex;
    use kg_kit::icons::IconName;

    use super::{IconButton, SpaceStep, space};
    use crate::design::geometry::chat::CODE_BLOCK_TOP;
    use crate::theme::TypeScale as _;
    use crate::theme::{radius, type_body, type_title};
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;

    /// The widest a line of agent prose runs inside the transcript's column: about 95 characters.
    pub(crate) const MEASURE: f32 = 640.;

    /// The body's line box over its size: 20 over 13, as the design names it.
    pub(crate) const LINE_HEIGHT: f32 = 20. / 13.;

    /// What a message's last block is, as far as the room beside it goes.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Ending {
        Words,
        /// A fenced code block or a table: a block that takes the whole column.
        Block,
    }

    /// The last block a markdown text draws, read from the same parser the view draws with: a
    /// fenced code block takes three backticks or three tildes, and a table is one wherever
    /// the markdown parser reads as the row of pipes.
    pub(crate) fn ending(text: &str) -> Ending {
        if text.trim().is_empty() {
            return Ending::Words;
        }
        let mut fence: Option<(u8, usize)> = None;
        let mut last_was_closed_fence = false;
        let mut last_block_start = 0usize;
        let mut prev_blank = true;
        let mut offset = 0usize;
        for line in text.split_inclusive('\n') {
            let trimmed_end = line.trim_end_matches(['\n', '\r']);
            let bytes = trimmed_end.as_bytes();
            let indent = bytes.iter().take_while(|&&b| b == b' ').count();
            let rest = &bytes[indent..];
            if let Some((ch, min_len)) = fence {
                if indent <= 3 && is_closing_fence(rest, ch, min_len) {
                    fence = None;
                    last_was_closed_fence = true;
                    prev_blank = false;
                }
            } else if rest.is_empty() || rest.iter().all(|&b| b == b' ' || b == b'\t') {
                prev_blank = true;
            } else {
                if indent <= 3 && rest.first() == Some(&b'<') {
                    return ending_mdast(text);
                }
                if (1..=3).contains(&indent) && fence_opener(rest).is_some() {
                    return ending_mdast(text);
                }
                if indent == 0
                    && let Some(opened) = fence_opener(rest)
                {
                    fence = Some(opened);
                    last_was_closed_fence = false;
                    last_block_start = offset;
                    prev_blank = false;
                } else {
                    if (prev_blank || last_was_closed_fence)
                        && indent == 0
                        && rest.first() != Some(&b'\t')
                    {
                        last_block_start = offset;
                    }
                    last_was_closed_fence = false;
                    prev_blank = false;
                }
            }
            offset += line.len();
        }
        if fence.is_some() || last_was_closed_fence {
            return Ending::Block;
        }
        let tail = &text[last_block_start..];
        let maybe_block = tail.contains('|')
            || tail
                .lines()
                .any(|line| line.starts_with("    ") || line.starts_with('\t'));
        if !maybe_block {
            return Ending::Words;
        }
        ending_mdast(tail)
    }

    fn fence_opener(rest: &[u8]) -> Option<(u8, usize)> {
        let ch = *rest.first()?;
        if ch != b'`' && ch != b'~' {
            return None;
        }
        let len = rest.iter().take_while(|&&b| b == ch).count();
        if len < 3 {
            return None;
        }
        if ch == b'`' && rest[len..].contains(&b'`') {
            return None;
        }
        Some((ch, len))
    }

    fn is_closing_fence(rest: &[u8], ch: u8, min_len: usize) -> bool {
        let len = rest.iter().take_while(|&&b| b == ch).count();
        len >= min_len && rest[len..].iter().all(|&b| b == b' ' || b == b'\t')
    }

    fn ending_mdast(text: &str) -> Ending {
        let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            markdown::to_mdast(text, &markdown::ParseOptions::gfm())
        }));
        match parsed {
            Ok(Ok(root)) => match root.children().and_then(|children| children.last()) {
                Some(markdown::mdast::Node::Code(_) | markdown::mdast::Node::Table(_)) => {
                    Ending::Block
                }
                _ => Ending::Words,
            },
            _ => Ending::Words,
        }
    }

    /// What the fenced blocks in the prose take: the transcript's own column, or the box they
    /// sit in, as inside a person's bubble.
    #[derive(Clone, Copy)]
    pub(crate) enum Blocks {
        Column(f32),
        Box,
    }

    pub(crate) fn view(
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
        order: u64,
        blocks: Blocks,
        cx: &App,
    ) -> TextView {
        const COPIED_FOR: Duration = Duration::from_millis(1500);
        let base: ElementId = id.into();
        let prefix = base.to_string();
        // A line break a person typed, or an agent wrote into its message, stays one: CommonMark
        // reads a single newline as a space, which turns a pasted log into one paragraph.
        TextView::markdown(base, text)
            .markdown_breaks()
            .style(style(blocks, cx))
            .selection_order(order)
            .code_block_actions(move |block, window, cx| {
                let code = block.code();
                let offset = block.span.map_or(0, |span| span.start);
                let id = format!("{prefix}-codeblock-copy-{offset}");
                let state = window.use_keyed_state(
                    ElementId::Name(format!("{id}-copied").into()),
                    cx,
                    |_, _| None::<gpui::Task<()>>,
                );
                let done = state.read(cx).is_some();
                let (icon, name) = if done {
                    (IconName::Check, "Copied")
                } else {
                    (IconName::Copy, "Copy code")
                };
                let mut row = h_flex().items_center().gap(px(space(SpaceStep::Xs, cx)));
                if let Some(lang) = block.lang().filter(|lang| !lang.is_empty()) {
                    row = row.child(
                        div()
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(lang),
                    );
                }
                let code_string = code.to_string();
                let button = format!("{id}-button");
                row.child(
                    div()
                        .id(ElementId::Name(id.clone().into()))
                        .ui_observe_as(Facts::button(name))
                        .child(IconButton::new(button, icon, name).skip_tab().on_click(
                            move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    code_string.clone(),
                                ));
                                state.update(cx, |timer, cx| {
                                    *timer = Some(cx.spawn(async move |this, cx| {
                                        cx.background_executor().timer(COPIED_FOR).await;
                                        _ = this.update(cx, |timer, cx| {
                                            *timer = None;
                                            cx.notify();
                                        });
                                    }));
                                    cx.notify();
                                });
                            },
                        )),
                )
            })
    }

    #[derive(Clone, PartialEq)]
    struct StyleKey {
        foreground: gpui::Hsla,
        muted_foreground: gpui::Hsla,
        link: gpui::Hsla,
        link_hover: gpui::Hsla,
        selection: gpui::Hsla,
        muted: gpui::Hsla,
        border: gpui::Hsla,
        table_head: gpui::Hsla,
        table_head_foreground: gpui::Hsla,
        table_hover: gpui::Hsla,
        accent: gpui::Hsla,
        dark: bool,
        title: u32,
        body: u32,
        above: u32,
        below: u32,
        radius: u32,
        column: Option<u32>,
    }

    thread_local! {
        static STYLE_CACHE: RefCell<Vec<(StyleKey, TextViewStyle)>> = const { RefCell::new(Vec::new()) };
    }

    pub(crate) fn style(blocks: Blocks, cx: &App) -> TextViewStyle {
        let theme = cx.theme();
        let title = type_title(cx);
        let body = type_body(cx);
        let above = space(SpaceStep::Lg, cx);
        let below = space(SpaceStep::Sm, cx);
        let radius = radius(cx);
        let key = StyleKey {
            foreground: theme.foreground,
            muted_foreground: theme.muted_foreground,
            link: theme.link,
            link_hover: theme.link_hover,
            selection: theme.selection,
            muted: theme.muted,
            border: theme.border,
            table_head: theme.table_head,
            table_head_foreground: theme.table_head_foreground,
            table_hover: theme.table_hover,
            accent: theme.accent,
            dark: theme.is_dark(),
            title: title.to_bits(),
            body: body.to_bits(),
            above: above.to_bits(),
            below: below.to_bits(),
            radius: radius.to_bits(),
            column: match blocks {
                Blocks::Column(width) => Some(width.to_bits()),
                Blocks::Box => None,
            },
        };
        if let Some(cached) = STYLE_CACHE.with(|cache| {
            cache
                .borrow()
                .iter()
                .find(|(seen, _)| *seen == key)
                .map(|(_, style)| style.clone())
        }) {
            return cached;
        }
        let corners = StyleRefinement::default().rounded(px(radius));
        let block = match blocks {
            Blocks::Column(width) => corners.clone().w(px(width)).pt(px(CODE_BLOCK_TOP)),
            Blocks::Box => corners.clone().pt(px(CODE_BLOCK_TOP)),
        };
        let built = TextViewStyle::default()
            .with_foreground(theme.foreground)
            .with_muted_foreground(theme.muted_foreground)
            .with_link(theme.link)
            .with_link_hover(theme.link_hover)
            .with_selection(theme.selection)
            .with_code_background(theme.muted)
            .with_border(theme.border)
            .with_heading(move |level| {
                let (size, weight) = match level {
                    1 | 2 => (title, FontWeight::SEMIBOLD),
                    3 => (body, FontWeight::SEMIBOLD),
                    _ => (body, FontWeight::MEDIUM),
                };
                StyleRefinement::default()
                    .text_size(px(size))
                    .font_weight(weight)
                    .pt(px(above))
                    .pb(px(below))
            })
            .with_code_block(block)
            .with_table(corners)
            .with_table_head(
                StyleRefinement::default()
                    .bg(theme.table_head)
                    .text_color(theme.table_head_foreground),
            )
            .with_table_row_hover(theme.table_hover)
            .with_inline_code(HighlightStyle {
                background_color: Some(theme.accent),
                ..Default::default()
            })
            .with_dark(theme.is_dark());
        STYLE_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() >= 4 {
                cache.remove(0);
            }
            cache.push((key, built.clone()));
        });
        built
    }
}

/// The gallery page's own columns: page geometry, not a theme size.
pub(crate) mod gallery {
    /// A swatch's box, and the wider column the token names need.
    pub(crate) const SWATCH: f32 = 120.;
    /// The meridian sample's box, and the ledger sample beside it.
    pub(crate) const MERIDIAN: f32 = 200.;
    pub(crate) const LEDGER: f32 = 240.;
}

/// The almanac page's own columns: page geometry, not a theme size.
pub(crate) mod almanac {
    /// The one measure the sentence, the engraved block, the timeline and the note share.
    pub(crate) const COLUMN: f32 = 760.;
    /// A row of the list: two lines, the seal and the constellation.
    pub(crate) const ROW: f32 = 44.;
    /// A schedule's own width in the sentence: a clock, an interval, a cron expression.
    pub(crate) const CLOCK: f32 = 64.;
    pub(crate) const MINUTES: f32 = 48.;
    pub(crate) const CRON: f32 = 160.;
    /// The engraved block's least height, three lines of text.
    pub(crate) const BODY_MIN: f32 = 72.;
    /// The timeline's height, and where its hairline runs through the marks.
    pub(crate) const TIMELINE: f32 = 48.;
    pub(crate) const TIMELINE_LINE: f32 = 23.5;
    /// The room one run's diamond takes on the timeline, so neighbouring marks never touch.
    pub(crate) const TIMELINE_MARK: f32 = 16.;
    /// A run's diamond in the list's constellation.
    pub(crate) const DIAMOND: f32 = 6.;
    /// A run's diamond on the page's timeline.
    pub(crate) const TIMELINE_DIAMOND: f32 = 8.;
    /// A program line typed in the sentence, and the options beside it.
    pub(crate) const PROGRAM: f32 = 180.;
    /// A row's leading seal: its circle, and the agent's mark inside it.
    pub(crate) const SEAL: f32 = 16.;
    pub(crate) const SEAL_MARK: f32 = 12.;
}

#[cfg(test)]
mod prose_test;

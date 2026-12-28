pub(crate) use crate::theme::palette::token_color;
pub(crate) use crate::theme::{
    FOCUS_WIDTH, SpaceScale, SpaceStep, TypeScale, control_height, disabled_ink, fixed,
    palette_tokens, radius, scrim, sky, space, terminal_ground,
};

macro_rules! setters {
    ($($name:ident($arg:ident: $ty:ty) => $field:ident = $val:expr),* $(,)?) => {
        $(pub(crate) fn $name(mut self, $arg: $ty) -> Self {
            self.$field = $val;
            self
        })*
    };
}

macro_rules! common_button_methods {
    () => {
        pub(crate) fn focus(mut self, focus: &gpui::FocusHandle) -> Self {
            self.focus = Some(focus.clone());
            self
        }

        pub(crate) fn on_click(
            mut self,
            on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
        ) -> Self {
            self.on_click = Some(std::rc::Rc::new(on_click));
            self
        }

        pub(crate) fn on_key_down(
            mut self,
            handler: impl Fn(&gpui::KeyDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
        ) -> Self {
            self.on_key_down = Some(std::rc::Rc::new(handler));
            self
        }

        pub(crate) fn menu(
            mut self,
            menu: impl Fn(
                kg_kit::component::menu::PopupMenu,
                &mut gpui::Window,
                &mut gpui::Context<kg_kit::component::menu::PopupMenu>,
            ) -> kg_kit::component::menu::PopupMenu
            + 'static,
        ) -> Self {
            self.menu = Some(std::rc::Rc::new(menu));
            self
        }
    };
}

pub(crate) mod alpha;
pub(crate) use alpha::FAINT;
mod button;
pub(crate) mod checkbox;
pub(crate) mod choice;
mod diamond;
mod field;
mod focus;
pub(crate) mod geometry;
mod icon_button;
pub(crate) mod kbd;
pub(crate) mod keycap;
pub(crate) mod modal;
pub(crate) mod motion;
pub(crate) mod note;
pub(crate) mod overlay;
mod page;
pub(crate) mod popover;
mod port;
mod row;
pub(crate) mod seal;
mod segmented;
mod text_width;

pub(crate) use button::{Button, Height, quiet, quiet_as};
pub(crate) use checkbox::Checkbox;
pub(crate) use diamond::Diamond;
pub(crate) use field::{
    FORM_LABEL, Field, FieldNote, flush_body, flush_input, inline_form, search_field,
};

pub(crate) fn display_serif(cx: &gpui::App) -> gpui::Div {
    use crate::theme::TypeScale as _;
    use gpui::Styled as _;
    let mut line = gpui::div()
        .type_display(cx)
        .font(crate::theme::serif_font());
    line.text_style().font_style = Some(gpui::FontStyle::Italic);
    line
}
pub(crate) use focus::tab_stop;
pub(crate) use icon_button::IconButton;
pub(crate) use kbd::Kbd;
pub(crate) use keycap::{Keycap, Ring, keycaps};
pub(crate) use page::{Empty, PageClose, PageHeader};
pub(crate) use port::scroll_port;
pub(crate) use row::Row;
pub(crate) use seal::{Glyph, Seal};
pub(crate) use segmented::{Segment, Segmented};
pub(crate) use text_width::text_width;

pub(crate) fn activation_key(stroke: &gpui::Keystroke) -> bool {
    !stroke.modifiers.modified() && matches!(stroke.key.as_str(), "enter" | "space")
}

pub(crate) fn brand(cx: &gpui::App) -> gpui::Hsla {
    token_color(palette_tokens(cx).accent)
}

pub(crate) fn hairline(cx: &gpui::App) -> gpui::Div {
    use gpui::Styled as _;
    use kg_kit::component::ActiveTheme as _;
    gpui::div().w_full().h(gpui::px(1.)).bg(cx.theme().border)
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

pub(crate) fn control_label(text: impl Into<gpui::SharedString>, cx: &gpui::App) -> gpui::Div {
    use gpui::{ParentElement as _, Styled as _};
    gpui::div()
        .text_size(gpui::px(crate::theme::type_body(cx)))
        .child(text.into())
}

pub(crate) const ROW_ONE_LINE: f32 = 28.;
pub(crate) const ROW_TWO_LINE: f32 = 44.;
pub(crate) const POWERS: usize = 5;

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

    pub(crate) const MEASURE: f32 = 640.;

    pub(crate) const LINE_HEIGHT: f32 = 20. / 13.;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Ending {
        Words,
        Block,
    }

    pub(crate) fn ending(text: &str) -> Ending {
        if text.trim().is_empty() {
            return Ending::Words;
        }
        let mut offset = 0;
        let mut lines = text.split_inclusive('\n').map(|line| {
            let start = offset;
            offset += line.len();
            let line = line.trim_end_matches(['\n', '\r']);
            let rest = line.trim_start_matches(' ');
            (start, line.len() - rest.len(), rest.as_bytes())
        });
        let mut last_block_start = 0;
        let mut starts_block = true;
        let mut ends_in_fence = false;
        while let Some((start, indent, rest)) = lines.next() {
            if rest.iter().all(|&b| b == b' ' || b == b'\t') {
                starts_block = true;
                continue;
            }
            let fence = fence_opener(rest);
            if indent <= 3 && (rest.starts_with(b"<") || (indent > 0 && fence.is_some())) {
                return ending_mdast(text);
            }
            let fence = fence.filter(|_| indent == 0);
            if fence.is_some() || (indent == 0 && starts_block && !rest.starts_with(b"\t")) {
                last_block_start = start;
            }
            ends_in_fence = fence.is_some();
            starts_block = ends_in_fence;
            if let Some((ch, min_len)) = fence
                && !lines
                    .any(|(_, indent, rest)| indent <= 3 && is_closing_fence(rest, ch, min_len))
            {
                return Ending::Block;
            }
        }
        if ends_in_fence {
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
                        .id(ElementId::Name(id.into()))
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

pub(crate) mod almanac {
    pub(crate) const COLUMN: f32 = 760.;
    pub(crate) const ROW: f32 = 44.;
    pub(crate) const CLOCK: f32 = 64.;
    pub(crate) const MINUTES: f32 = 48.;
    pub(crate) const CRON: f32 = 160.;
    pub(crate) const BODY_MIN: f32 = 72.;
    pub(crate) const TIMELINE: f32 = 48.;
    pub(crate) const TIMELINE_LINE: f32 = 23.5;
    pub(crate) const TIMELINE_MARK: f32 = 16.;
    pub(crate) const DIAMOND: f32 = 6.;
    pub(crate) const TIMELINE_DIAMOND: f32 = 8.;
    pub(crate) const PROGRAM: f32 = 180.;
    pub(crate) const SEAL: f32 = 16.;
    pub(crate) const SEAL_MARK: f32 = 12.;
}

#[cfg(test)]
mod prose_test;

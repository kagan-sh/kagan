use crate::theme;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
use kg_domain::DiffLineKind;
use kg_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};

use super::Kagan;
use super::rows::ReviewRow;
use crate::design::{FOCUS_WIDTH, SpaceStep, alpha, fixed, geometry::review, space};

// One line of code, shared by the inline row and the side-by-side halves.
pub(super) fn row_height() -> gpui::Rems {
    gpui::rems(review::ROW_HEIGHT_REMS)
}

pub(super) fn gutter() -> gpui::Pixels {
    px(review::GUTTER_WIDTH)
}

impl Kagan {
    pub(super) fn collapsed_fold(&self, lines: &[kg_domain::DiffLine]) -> Option<u32> {
        let key = fold_key(lines)?;
        let open = self
            .screen
            .review()
            .is_some_and(|review| review.expanded.contains(&key));
        (!open).then_some(key)
    }

    pub(super) fn review_row(
        &self,
        index: usize,
        row: &ReviewRow,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match row {
            ReviewRow::Fold { lines } => match self.collapsed_fold(lines) {
                Some(key) => Self::review_fold_closed(key, lines, compact, cx),
                None => self.review_fold_open(index, lines, cx),
            },
            ReviewRow::Line { line, changed } => self.review_line(
                line,
                changed.as_ref(),
                self.screen.review().is_some_and(|review| {
                    review.selecting.is_some() || review.match_row == Some(index)
                }),
                cx,
            ),
        }
    }

    pub(super) fn review_fold_closed(
        key: u32,
        lines: &[kg_domain::DiffLine],
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        h_flex()
            .id(ElementId::Name(format!("review-fold-{key}").into()))
            .ui_observe_as(Facts::button(format!("{} unmodified lines", lines.len())))
            .w_full()
            .when(compact, |row| row.h(row_height()))
            .when(!compact, |row| row.h(px(space(SpaceStep::Xl, cx))))
            .items_center()
            .bg(cx.theme().secondary.opacity(alpha::FOLD))
            .hover(|row| row.bg(cx.theme().secondary))
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .child(
                h_flex().w(gutter()).flex_none().justify_center().child(
                    Icon::new(kg_kit::icons::IconName::ChevronsUpDown)
                        .xsmall()
                        .text_color(cx.theme().muted_foreground),
                ),
            )
            .child(
                div()
                    .pl(px(space(SpaceStep::Xs, cx)))
                    .child(format!("{} unmodified lines", lines.len())),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(review) = this.screen.review_mut() {
                    review.expanded.insert(key);
                }
                this.focus_review(window, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    pub(super) fn review_fold_open(
        &self,
        index: usize,
        lines: &[kg_domain::DiffLine],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = self
            .screen
            .review()
            .is_some_and(|review| review.selecting.is_some() || review.match_row == Some(index));
        v_flex()
            .children(
                lines
                    .iter()
                    .map(|line| self.review_line(line, None, selected, cx))
                    .collect::<Vec<_>>(),
            )
            .into_any_element()
    }

    fn review_line(
        &self,
        line: &kg_domain::DiffLine,
        changed: Option<&std::ops::Range<usize>>,
        selected: bool,
        cx: &mut Context<Kagan>,
    ) -> AnyElement {
        let Some((side, number)) = line_key(line) else {
            return div().into_any_element();
        };
        let on_cursor = self.screen.review().is_some_and(|review| {
            review
                .cursor
                .is_some_and(|(side, number)| line_has_key(line, side, number))
        });
        let width = line_width(&line.text, cx);
        let cell = self.review_cell(side, number, line, changed, selected || on_cursor, cx);
        let old = (line.kind == DiffLineKind::Context)
            .then_some(line.old)
            .flatten();
        if self.layout.review.wrap {
            let mut row = v_flex()
                .w_full()
                .min_w_0()
                .child(cell)
                .child(self.inline_comments(side, number, cx))
                .child(self.inline_annotations(side, number, cx));
            if let Some(old) = old {
                row = row
                    .child(self.inline_comments(kg_domain::DiffSide::Old, old, cx))
                    .child(self.inline_annotations(kg_domain::DiffSide::Old, old, cx));
            }
            return row.into_any_element();
        }
        let fade = line_fade(width, self.review_edge(), cx);
        let mut row = v_flex()
            .relative()
            .min_w(width)
            .child(cell)
            .children(fade)
            .child(self.inline_comments(side, number, cx))
            .child(self.inline_annotations(side, number, cx));
        if let Some(old) = old {
            row = row
                .child(self.inline_comments(kg_domain::DiffSide::Old, old, cx))
                .child(self.inline_annotations(kg_domain::DiffSide::Old, old, cx));
        }
        row.into_any_element()
    }

    pub(super) fn review_cell(
        &self,
        side: kg_domain::DiffSide,
        number: u32,
        line: &kg_domain::DiffLine,
        changed: Option<&std::ops::Range<usize>>,
        marked: bool,
        cx: &mut Context<Kagan>,
    ) -> AnyElement {
        let color = match line.kind {
            DiffLineKind::Add => Some(theme::added(cx)),
            DiffLineKind::Remove => Some(cx.theme().danger),
            DiffLineKind::Context => None,
        };
        let background = color.map(|color| color.opacity(alpha::TINT));
        let width = line_width(&line.text, cx);
        let wrap = self.layout.review.wrap;
        let commentable = owns_comment(line, side, number);
        let mut row = h_flex()
            .when(!wrap, |row| row.min_w(width))
            .when(wrap, |row| row.w_full().min_w_0())
            .font_family(cx.theme().mono_font_family.clone())
            .group("review-line")
            .when(!wrap, |row| row.h(row_height()))
            .text_size(px(crate::theme::type_mono(cx)))
            .line_height(row_height())
            .id(ElementId::Name(
                format!("review-line-{side:?}-{number}").into(),
            ))
            .when(commentable, |row| {
                row.on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, _| {
                        if let Some(review) = this.screen.review_mut() {
                            review.drag = Some((side, number));
                        }
                    }),
                )
                .on_mouse_up(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        let start = this
                            .screen
                            .review_mut()
                            .and_then(|review| review.drag.take());
                        if let Some((anchor_side, anchor)) =
                            start.filter(|(anchor_side, anchor)| {
                                *anchor_side == side && *anchor != number
                            })
                        {
                            this.begin_comment(
                                anchor_side,
                                anchor.min(number),
                                anchor.max(number),
                                window,
                                cx,
                            );
                        }
                    }),
                )
            })
            .when(!wrap, gpui::Styled::whitespace_nowrap)
            .items_start()
            .flex_shrink_0()
            .when_some(background, gpui::Styled::bg);
        row = row.child(Self::review_gutter(
            side,
            number,
            color,
            commentable,
            marked,
            cx,
        ));
        let styled = styled_line(&line.text, changed, color);
        row.child(painted_line(styled, wrap, cx)).into_any_element()
    }
    fn review_edge(&self) -> gpui::Pixels {
        self.screen.review().map_or(px(0.), |review| {
            review.scroll.bounds().size.width - review.scroll.offset().x
        })
    }
    fn review_gutter(
        side: kg_domain::DiffSide,
        number: u32,
        color: Option<gpui::Hsla>,
        commentable: bool,
        marked: bool,
        cx: &mut Context<Kagan>,
    ) -> AnyElement {
        let mut gutter = h_flex()
            .id(ElementId::Name(format!("comment-{side:?}-{number}").into()))
            .relative()
            .w(gutter())
            .h(row_height())
            .flex_shrink_0()
            .items_center()
            .pr(px(space(SpaceStep::Sm, cx)))
            .text_color(color.unwrap_or(cx.theme().muted_foreground))
            // The cursor's line is marked in the gutter alone: a 2-point ring on its right edge,
            // never a box over the whole row. It is a bar of its own because an added or removed
            // row already spends the gutter's one border colour on its own tint.
            .when(marked, |gutter| {
                gutter.child(
                    div()
                        .absolute()
                        .right_0()
                        .top_0()
                        .bottom_0()
                        .w(px(crate::theme::FOCUS_WIDTH))
                        .bg(cx.theme().ring),
                )
            })
            .when_some(color, |gutter, color| {
                gutter
                    // Over the row's 0.10 tint, this reads as 0.18.
                    .bg(color.opacity(alpha::GUTTER_TINT))
                    .border_l(px(FOCUS_WIDTH))
                    .border_color(color)
            });
        if commentable {
            gutter = gutter.child(
                h_flex()
                    .size(px(fixed::MARK_SLOT))
                    .flex_none()
                    .justify_center()
                    .rounded(cx.theme().radius / 2.)
                    .bg(cx.theme().primary)
                    .invisible()
                    .group_hover("review-line", gpui::Styled::visible)
                    .child(
                        Icon::new(kg_kit::icons::IconName::Plus)
                            .xsmall()
                            .text_color(cx.theme().primary_foreground),
                    ),
            );
        }
        let gutter = gutter.child(div().flex_1().text_right().child(number.to_string()));
        if commentable {
            gutter
                .ui_observe_as(Facts::button("Add comment"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.begin_comment(side, number, number, window, cx);
                }))
                .into_any_element()
        } else {
            gutter
                .ui_observe_as(Facts::label("Line number", number.to_string()))
                .into_any_element()
        }
    }
}

pub(super) fn fold_key(lines: &[kg_domain::DiffLine]) -> Option<u32> {
    lines.first().and_then(|line| line.new.or(line.old))
}

pub(super) fn line_key(line: &kg_domain::DiffLine) -> Option<(kg_domain::DiffSide, u32)> {
    match line.kind {
        DiffLineKind::Remove => line.old.map(|number| (kg_domain::DiffSide::Old, number)),
        DiffLineKind::Add | DiffLineKind::Context => {
            line.new.map(|number| (kg_domain::DiffSide::New, number))
        }
    }
}

pub(super) fn line_has_key(
    line: &kg_domain::DiffLine,
    side: kg_domain::DiffSide,
    number: u32,
) -> bool {
    line_key(line) == Some((side, number))
        || (side == kg_domain::DiffSide::Old && line.old == Some(number))
}

// A line has one comment target: its canonical side. The other half of a side-by-side unchanged
// row draws the number and takes no comment, so no note lands where only the two-column view
// could draw it.
pub(super) fn owns_comment(
    line: &kg_domain::DiffLine,
    side: kg_domain::DiffSide,
    number: u32,
) -> bool {
    line_key(line) == Some((side, number))
}

pub(super) fn line_keys(rows: &[ReviewRow]) -> Vec<(kg_domain::DiffSide, u32)> {
    rows.iter()
        .filter_map(|row| match row {
            ReviewRow::Line { line, .. } => line_key(line),
            ReviewRow::Fold { .. } => None,
        })
        .collect()
}

fn row_line_key(row: &ReviewRow) -> Option<(kg_domain::DiffSide, u32)> {
    match row {
        ReviewRow::Line { line, .. } => line_key(line),
        ReviewRow::Fold { .. } => None,
    }
}

pub(super) fn step_line(
    rows: &[ReviewRow],
    cursor: Option<(kg_domain::DiffSide, u32)>,
    forward: bool,
) -> Option<((kg_domain::DiffSide, u32), usize)> {
    let edge = || {
        if forward {
            rows.iter()
                .enumerate()
                .find_map(|(index, row)| row_line_key(row).map(|key| (key, index)))
        } else {
            rows.iter()
                .enumerate()
                .rev()
                .find_map(|(index, row)| row_line_key(row).map(|key| (key, index)))
        }
    };
    let Some(cursor) = cursor else {
        return edge();
    };
    let Some(at) = rows
        .iter()
        .position(|row| row_line_key(row) == Some(cursor))
    else {
        return edge();
    };
    let step = if forward {
        rows.iter()
            .enumerate()
            .skip(at + 1)
            .find_map(|(index, row)| row_line_key(row).map(|key| (key, index)))
    } else {
        rows.iter()
            .enumerate()
            .take(at)
            .rev()
            .find_map(|(index, row)| row_line_key(row).map(|key| (key, index)))
    };
    step.or(Some((cursor, at)))
}

fn styled_line(
    text: &str,
    changed: Option<&std::ops::Range<usize>>,
    tint: Option<gpui::Hsla>,
) -> gpui::StyledText {
    let highlight = match (changed, tint) {
        (Some(range), Some(tint))
            if range.end <= text.len()
                && range.start < range.end
                && text.is_char_boundary(range.start)
                && text.is_char_boundary(range.end)
                && text
                    .get(range.clone())
                    .is_some_and(|word| !word.trim().is_empty()) =>
        {
            Some((
                range.clone(),
                gpui::HighlightStyle {
                    background_color: Some(tint.opacity(alpha::WORD_TINT)),
                    ..Default::default()
                },
            ))
        }
        _ => None,
    };
    let styled = gpui::StyledText::new(text.to_owned());
    match highlight {
        Some(highlight) => styled.with_highlights([highlight]),
        None => styled,
    }
}

fn painted_line(styled: gpui::StyledText, wrap: bool, cx: &Context<Kagan>) -> AnyElement {
    div()
        .pl(px(space(SpaceStep::Xs, cx)))
        .when(wrap, |line| line.flex_1().min_w_0().whitespace_normal())
        .when(!wrap, |line| line.flex_shrink_0().whitespace_nowrap())
        .child(styled)
        .into_any_element()
}

pub(super) fn line_width(text: &str, cx: &Context<Kagan>) -> gpui::Pixels {
    // The gutter takes about eight columns on the left of the code.
    gpui::px(crate::theme::mono_width(
        crate::theme::mono_columns(text).saturating_add(8),
        cx,
    ))
}

pub(super) fn line_fade(
    width: gpui::Pixels,
    edge: gpui::Pixels,
    cx: &Context<Kagan>,
) -> Option<AnyElement> {
    let fade = px(review::LINE_FADE_WIDTH);
    (edge > fade && width > edge).then(|| {
        div()
            .absolute()
            .top_0()
            .left(edge - fade)
            .w(fade)
            .h(row_height())
            .bg(gpui::linear_gradient(
                90.,
                gpui::linear_color_stop(cx.theme().background.opacity(0.), 0.),
                gpui::linear_color_stop(cx.theme().background, 1.),
            ))
            .into_any_element()
    })
}

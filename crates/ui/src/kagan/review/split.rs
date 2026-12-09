use std::ops::Range;

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement as _, Pixels, Styled as _, div, px,
};
use kg_domain::{DiffLine, DiffSide};

use super::lines::{GUTTER, ROW_HEIGHT, fold_key, line_fade, line_key, line_width, owns_comment};
use super::rows::{ReviewRow, SplitRow, split_rows};
use crate::kagan::Kagan;

/// The narrowest a code column may be, in the theme's mono columns, before the file draws inline.
const MIN_COLUMNS: usize = 40;
const INSET: f32 = 4.;

// One half of a drawn row: the side it paints, its number on that side, and the line they come from.
#[derive(Clone, Copy)]
struct SideLine<'a> {
    side: DiffSide,
    number: u32,
    line: &'a DiffLine,
    changed: Option<&'a Range<usize>>,
}

impl SideLine<'_> {
    // Only a line's canonical side takes a comment, so a note always has a half in both layouts.
    fn commentable(self) -> bool {
        owns_comment(self.line, self.side, self.number)
    }
}

impl Kagan {
    /// The review's width rule: under 640 points the file and its tree take turns.
    pub(super) fn review_narrow(&self) -> bool {
        f32::from(self.viewport)
            - if self.panes.left {
                f32::from(self.layout.left_width)
            } else {
                0.
            }
            < 640.
    }

    pub(super) fn review_body_width(&self) -> f32 {
        let left = if self.panes.left {
            f32::from(self.layout.left_width)
        } else {
            0.
        };
        let right = if self.panes.right {
            f32::from(self.layout.right_width)
        } else {
            0.
        };
        let centre = f32::from(self.viewport) - super::super::layout::RAIL_WIDTH - left - right;
        let tree =
            !self.review_narrow() && self.screen.review().is_some_and(|review| review.tree_shown);
        centre - if tree { super::tree::WIDTH } else { 0. }
    }

    pub(super) fn review_side_by_side(&self, cx: &App) -> bool {
        self.layout.review.split && self.review_body_width() >= side_by_side_room(cx)
    }

    pub(super) fn review_split_row(
        &self,
        rows: &[ReviewRow],
        row: SplitRow,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match row {
            SplitRow::Fold(index) => self.review_split_fold(rows, index, cx),
            SplitRow::Pair { old, new } => {
                let column = px(self.review_body_width() / 2.);
                let marked = self.pair_marked(rows, old, new);
                h_flex()
                    .w_full()
                    .items_stretch()
                    .child(self.split_side(
                        old.and_then(|at| side_of(rows, at, DiffSide::Old)),
                        column,
                        marked,
                        cx,
                    ))
                    .child(div().w_px().flex_none().bg(cx.theme().border))
                    .child(self.split_side(
                        new.and_then(|at| side_of(rows, at, DiffSide::New)),
                        column,
                        marked,
                        cx,
                    ))
                    .into_any_element()
            }
        }
    }

    fn review_split_fold(
        &self,
        rows: &[ReviewRow],
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ReviewRow::Fold { lines } = &rows[index] else {
            return div().into_any_element();
        };
        match fold_key(lines) {
            Some(key)
                if !self
                    .screen
                    .review()
                    .is_some_and(|review| review.expanded.contains(&key)) =>
            {
                Self::review_fold_closed(key, lines, cx)
            }
            _ => {
                let column = px(self.review_body_width() / 2.);
                v_flex()
                    .w_full()
                    .children(
                        lines
                            .iter()
                            .map(|line| self.split_fold_line(line, index, column, cx)),
                    )
                    .into_any_element()
            }
        }
    }

    fn split_fold_line(
        &self,
        line: &DiffLine,
        index: usize,
        column: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let marked =
            self.screen.review().is_some_and(|review| {
                review.selecting.is_some() || review.match_row == Some(index)
            }) || self.cursor_on(line);
        let side = |side: DiffSide, number: u32| SideLine {
            side,
            number,
            line,
            changed: None,
        };
        h_flex()
            .w_full()
            .items_stretch()
            .child(self.split_side(
                line.old.map(|number| side(DiffSide::Old, number)),
                column,
                marked,
                cx,
            ))
            .child(div().w_px().flex_none().bg(cx.theme().border))
            .child(self.split_side(
                line.new.map(|number| side(DiffSide::New, number)),
                column,
                marked,
                cx,
            ))
            .into_any_element()
    }

    fn split_side(
        &self,
        line: Option<SideLine<'_>>,
        column: Pixels,
        marked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(line) = line else {
            return div().flex_1().min_w_0().h(ROW_HEIGHT).into_any_element();
        };
        let fade = if self.layout.review.wrap {
            None
        } else {
            line_fade(line_width(&line.line.text, cx), column, cx)
        };
        v_flex()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .child(self.review_cell(
                        line.side,
                        line.number,
                        line.line,
                        line.changed,
                        marked,
                        cx,
                    ))
                    .children(fade),
            )
            .children(
                line.commentable()
                    .then(|| self.comments_under(line.side, line.number, cx)),
            )
            .into_any_element()
    }

    fn pair_marked(&self, rows: &[ReviewRow], old: Option<usize>, new: Option<usize>) -> bool {
        let Some(review) = self.screen.review() else {
            return false;
        };
        if review.selecting.is_some() {
            return true;
        }
        if old
            .into_iter()
            .chain(new)
            .any(|at| review.match_row == Some(at))
        {
            return true;
        }
        let Some(cursor) = review.cursor else {
            return false;
        };
        [old, new].into_iter().flatten().any(|at| {
            rows.get(at).is_some_and(
                |row| matches!(row, ReviewRow::Line { line, .. } if line_key(line) == Some(cursor)),
            )
        })
    }

    fn cursor_on(&self, line: &DiffLine) -> bool {
        self.screen.review().is_some_and(|review| {
            review
                .cursor
                .is_some_and(|cursor| line_key(line) == Some(cursor))
        })
    }
}

fn side_of(rows: &[ReviewRow], index: usize, side: DiffSide) -> Option<SideLine<'_>> {
    let ReviewRow::Line { line, changed } = rows.get(index)? else {
        return None;
    };
    let number = match side {
        DiffSide::Old => line.old,
        DiffSide::New => line.new,
    }?;
    Some(SideLine {
        side,
        number,
        line,
        changed: changed.as_ref(),
    })
}

pub(super) fn split_row_of(rows: &[ReviewRow], canonical: usize) -> Option<usize> {
    split_rows(rows).iter().position(|row| match row {
        SplitRow::Fold(at) => *at == canonical,
        SplitRow::Pair { old, new } => *old == Some(canonical) || *new == Some(canonical),
    })
}

pub(super) fn side_by_side_room(cx: &App) -> f32 {
    2. * (crate::theme::mono_width(MIN_COLUMNS, cx) + f32::from(GUTTER) + INSET)
}

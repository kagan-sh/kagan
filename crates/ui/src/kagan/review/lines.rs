use super::Kagan;
use gpui::{AnyElement, Context, IntoElement as _, ParentElement as _, Styled as _, Window, div};
use kg_domain::{DiffLine, DiffLineKind, DiffSide};
use kg_kit::component::v_flex;
use kg_ui_shared::review::lines::{
    LineActions, LineCell, fold_closed, fold_key, line_cell, line_fade, line_has_key, line_key,
    line_width,
};
use kg_ui_shared::review::rows::ReviewRow;
use std::rc::Rc;
fn line_actions(cx: &mut Context<Kagan>) -> LineActions {
    let start_entity = cx.entity();
    let finish_entity = cx.entity();
    let comment_entity = cx.entity();
    LineActions {
        start: Rc::new(move |side, number, cx| {
            start_entity.update(cx, |this, _| {
                if let Some(review) = this.screen.review_mut() {
                    review.drag = Some((side, number));
                }
            });
        }),
        finish: Rc::new(move |side, number, window, cx| {
            finish_entity.update(cx, |this, cx| {
                let start = this
                    .screen
                    .review_mut()
                    .and_then(|review| review.drag.take());
                if let Some((anchor_side, anchor)) =
                    start.filter(|(anchor_side, anchor)| *anchor_side == side && *anchor != number)
                {
                    this.begin_comment(
                        anchor_side,
                        anchor.min(number),
                        anchor.max(number),
                        window,
                        cx,
                    );
                }
            });
        }),
        comment: Rc::new(move |side, number, window, cx| {
            comment_entity.update(cx, |this, cx| {
                this.begin_comment(side, number, number, window, cx);
            });
        }),
    }
}
pub(super) fn fold_closed_row(
    key: u32,
    lines: &[DiffLine],
    compact: bool,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let entity = cx.entity();
    let on_expand = Rc::new(move |key, window: &mut Window, cx: &mut gpui::App| {
        entity.update(cx, |this, cx| {
            if let Some(review) = this.screen.review_mut() {
                review.expanded.insert(key);
            }
            this.focus_review(window, cx);
            cx.notify();
        });
    });
    fold_closed(key, lines, compact, on_expand, cx)
}
impl Kagan {
    pub(super) fn collapsed_fold(&self, lines: &[DiffLine]) -> Option<u32> {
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
                Some(key) => fold_closed_row(key, lines, compact, cx),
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
    fn review_fold_open(
        &self,
        index: usize,
        lines: &[DiffLine],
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
        line: &DiffLine,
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
                    .child(self.inline_comments(DiffSide::Old, old, cx))
                    .child(self.inline_annotations(DiffSide::Old, old, cx));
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
                .child(self.inline_comments(DiffSide::Old, old, cx))
                .child(self.inline_annotations(DiffSide::Old, old, cx));
        }
        row.into_any_element()
    }
    pub(super) fn review_cell(
        &self,
        side: DiffSide,
        number: u32,
        line: &DiffLine,
        changed: Option<&std::ops::Range<usize>>,
        marked: bool,
        cx: &mut Context<Kagan>,
    ) -> AnyElement {
        let actions = line_actions(cx);
        line_cell(
            &LineCell {
                side,
                number,
                line,
                changed,
                marked,
                wrap: self.layout.review.wrap,
            },
            &actions,
            cx,
        )
    }
    fn review_edge(&self) -> gpui::Pixels {
        self.screen.review().map_or(gpui::px(0.), |review| {
            review.scroll.bounds().size.width - review.scroll.offset().x
        })
    }
}

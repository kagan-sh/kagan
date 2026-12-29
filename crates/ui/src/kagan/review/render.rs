use crate::design::{IconButton, SpaceStep, fixed, space};
use crate::kagan::actions::NAV_CONTEXT;
use crate::kagan::{Kagan, dispatch};
use crate::theme::TypeScale as _;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ListHorizontalSizingBehavior,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window, div, px,
    uniform_list,
};
use kg_domain::Op;
use kg_kit::component::input::{Copy, Input, SelectAll};
use kg_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};

use super::{
    AddComment, CONTEXT, CloseReview, ExtendNextLine, ExtendPrevLine, FindInDiff, NextChange,
    NextFile, NextLine, NextMatch, PrevChange, PrevFile, PrevLine, PrevMatch, SendReview,
    ToggleSplit, ToggleViewed, ToggleWrap, change_position,
};
use crate::kagan::review::model::{Pane, Review};
use crate::kagan::review::rows::ReviewRow;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
impl Kagan {
    pub(in crate::kagan) fn render_review(
        &self,
        replaced: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(review) = self.screen.review() else {
            return div().into_any_element();
        };
        let narrow = self.review_narrow();
        v_flex()
            .id("review")
            .ui_observe_as(Facts::button(review.path.clone()))
            .key_context(CONTEXT)
            .size_full()
            .min_w_0()
            .min_h_0()
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                if let Some(review) = this.screen.review_mut() {
                    review.selecting = Some(());
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy_shown(cx)))
            .on_action(cx.listener(|this, _: &NextFile, _, cx| this.review_file(true, cx)))
            .on_action(cx.listener(|this, _: &PrevFile, _, cx| this.review_file(false, cx)))
            .on_action(cx.listener(|this, _: &ToggleViewed, _, cx| this.toggle_viewed(cx)))
            .on_action(cx.listener(|_, _: &ToggleWrap, _, cx| {
                dispatch::logged(Op::Window(kg_domain::WindowOp::ToggleReviewWrap), cx);
            }))
            .on_action(cx.listener(|_, _: &ToggleSplit, _, cx| {
                dispatch::logged(Op::Window(kg_domain::WindowOp::ToggleReviewSplit), cx);
            }))
            .on_action(cx.listener(|this, _: &SendReview, window, cx| {
                if this.draft_focused(window, cx) {
                    this.add_comment(window, cx);
                }
                this.send_review(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseReview, window, cx| {
                if this.draft_focused(window, cx) {
                    this.cancel_comment(window, cx);
                } else {
                    super::state::close_review(this, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NextChange, _, cx| {
                super::state::next_change(this, cx);
            }))
            .on_action(cx.listener(|this, _: &PrevChange, _, cx| {
                super::state::prev_change(this, cx);
            }))
            .on_action(cx.listener(|this, _: &FindInDiff, window, cx| {
                super::search::find_in_review(this, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextLine, _, cx| {
                super::state::move_comment_cursor(this, true, false, cx);
            }))
            .on_action(cx.listener(|this, _: &PrevLine, _, cx| {
                super::state::move_comment_cursor(this, false, false, cx);
            }))
            .on_action(cx.listener(|this, _: &ExtendNextLine, _, cx| {
                super::state::move_comment_cursor(this, true, true, cx);
            }))
            .on_action(cx.listener(|this, _: &ExtendPrevLine, _, cx| {
                super::state::move_comment_cursor(this, false, true, cx);
            }))
            .on_action(cx.listener(|this, _: &AddComment, window, cx| {
                super::state::comment_on_cursor(this, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextMatch, _, cx| {
                super::search::search_match(this, true, cx);
            }))
            .on_action(cx.listener(|this, _: &PrevMatch, _, cx| {
                super::search::search_match(this, false, cx);
            }))
            .child(self.review_summary(window, cx))
            .child(match replaced {
                Some(body) => h_flex()
                    .items_stretch()
                    .flex_1()
                    .min_h_0()
                    .child(Self::review_keys(review, body)),
                None => h_flex()
                    .flex_1()
                    .min_h_0()
                    .when(!narrow || review.pane == Pane::File, |row| {
                        row.child(self.review_file_column(review, narrow, cx))
                    })
                    .when(
                        (!narrow && review.tree_shown) || (narrow && review.pane == Pane::Files),
                        |row| row.child(self.review_tree(narrow, window, cx)),
                    ),
            })
            .child(self.review_comments(cx))
            .into_any_element()
    }

    // A selected review copies the patch it shows, and the copy takes the highlight with it.
    fn copy_shown(&mut self, cx: &mut Context<Self>) {
        let Some(shown) = self
            .screen
            .review()
            .filter(|review| review.selecting.is_some())
            .map(|review| review.shown.clone())
        else {
            return;
        };
        self.copy(shown, None, cx);
        if let Some(review) = self.screen.review_mut() {
            review.selecting = None;
        }
        cx.notify();
    }

    fn review_keys(review: &Review, body: AnyElement) -> AnyElement {
        div()
            .id("review-keys")
            .ui_container()
            .flex_1()
            .min_h_0()
            .key_context(NAV_CONTEXT)
            .track_focus(&review.focus)
            .tab_stop(true)
            // The gutter's 2-point bar is the pane's focus mark: a frame around the whole patch
            // would box the one line C19 wants marked.
            .child(body)
            .into_any_element()
    }

    fn review_file_column(
        &self,
        review: &Review,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let position = change_position(review);
        let body = self.review_body(review, cx);
        v_flex()
            .flex_1()
            .h_full()
            .min_w_0()
            .min_h_0()
            .child(
                h_flex()
                    .id("review-file-bar")
                    .ui_container()
                    .h(px(fixed::BAR_HEIGHT))
                    .flex_none()
                    .px(px(space(SpaceStep::Md, cx)))
                    .gap(px(space(SpaceStep::Md, cx)))
                    .items_center()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .when(narrow, |bar| {
                        bar.child(Self::review_pane_toggle(review, cx))
                    })
                    .child(Self::review_position(position, cx))
                    .child(div().flex_1())
                    .child(super::actions::review_actions(self, review, cx)),
            )
            .when(review.searching.is_some(), |column| {
                column.child(
                    div()
                        .id("review-search")
                        .ui_observe_as(Facts::input("Find in file", &review.search, cx))
                        .w_full()
                        .px(px(space(SpaceStep::Md, cx)))
                        .py(px(space(SpaceStep::Xs, cx)))
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(
                            Input::new(&review.search)
                                .text_size(gpui::px(crate::theme::type_body(cx)))
                                .small(),
                        ),
                )
            })
            // The body is the review's one Tab stop: a real area that draws its ring while it has
            // the keys, so the gutter's cursor is never a keyboard path into nowhere.
            .child(Self::review_keys(review, body))
            .into_any_element()
    }

    fn review_position(position: String, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("review-position")
            .ui_observe_as(Facts {
                role: Role::Label,
                value: Some(position.clone().into()),
                ..Facts::button("Change position")
            })
            .flex_none()
            .whitespace_nowrap()
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .child(position)
            .into_any_element()
    }

    pub(super) fn review_pane_toggle(review: &Review, cx: &mut Context<Self>) -> AnyElement {
        let label = if review.pane == Pane::Files {
            "Show file"
        } else {
            "Files"
        };
        crate::kagan::controls::control(
            "review-toggle-files",
            Facts::button(label),
            IconButton::new(
                "button-review-toggle-files",
                kg_kit::icons::IconName::PanelRight,
                label,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                if let Some(review) = this.screen.review_mut() {
                    review.pane = if review.pane == Pane::Files {
                        Pane::File
                    } else {
                        Pane::Files
                    };
                    window.focus(&review.focus, cx);
                }
                cx.notify();
            })),
        )
        .into_any_element()
    }

    fn review_body(&self, review: &Review, cx: &mut Context<Self>) -> AnyElement {
        if let Some(notice) = &review.notice {
            return div()
                .id("review-notice")
                .ui_observe_as(Facts {
                    role: Role::Label,
                    value: Some(notice.clone().into()),
                    ..Facts::button("Review notice")
                })
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(notice.clone())
                .into_any_element();
        }
        let side_by_side = self.review_side_by_side(cx);
        if !side_by_side && self.review_virtual_rows(cx) {
            let count = review.rows.len();
            let widest = review.widest_row;
            let render = cx.processor(
                move |this: &mut Kagan, range: std::ops::Range<usize>, _window, cx| {
                    let Some(review) = this.screen.review() else {
                        return Vec::new();
                    };
                    range
                        .filter_map(|index| {
                            let row = review.rows.get(index)?;
                            Some(this.review_row(index, row, true, cx))
                        })
                        .collect::<Vec<_>>()
                },
            );
            return div()
                .relative()
                .size_full()
                .min_h_0()
                .child(
                    uniform_list("review-rows", count, render)
                        .with_width_from_item(widest)
                        .with_horizontal_sizing_behavior(
                            ListHorizontalSizingBehavior::Unconstrained,
                        )
                        .track_scroll(&review.list_scroll)
                        .ui_container()
                        .size_full(),
                )
                .into_any_element();
        }
        let rows: Vec<AnyElement> = if side_by_side {
            review
                .split
                .iter()
                .copied()
                .map(|row| self.review_split_row(&review.rows, row, cx))
                .collect()
        } else {
            review
                .rows
                .iter()
                .enumerate()
                .map(|(index, row)| self.review_row(index, row, false, cx))
                .collect()
        };
        div()
            .relative()
            .size_full()
            .min_h_0()
            .child(
                div()
                    .id("review-rows")
                    .ui_container()
                    .size_full()
                    .when(
                        self.layout.review.wrap || side_by_side,
                        gpui::StatefulInteractiveElement::overflow_y_scroll,
                    )
                    .when(
                        !self.layout.review.wrap && !side_by_side,
                        gpui::StatefulInteractiveElement::overflow_scroll,
                    )
                    .track_scroll(&review.scroll)
                    .children(rows),
            )
            .into_any_element()
    }

    pub(super) fn review_virtual_rows(&self, cx: &App) -> bool {
        let Some(review) = self.screen.review() else {
            return false;
        };
        !self.layout.review.wrap
            && !self.review_side_by_side(cx)
            && !self
                .review_drafts
                .has_notes(&review.thread, review.scope, &review.path)
            && self
                .agent_annotations
                .count(&review.thread, review.scope, &review.path)
                == 0
            && !review.rows.iter().any(
                |row| matches!(row, ReviewRow::Fold { lines } if self.collapsed_fold(lines).is_none()),
            )
    }
}

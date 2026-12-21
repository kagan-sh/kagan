use std::collections::BTreeMap;

use gpui::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, Window, div, px,
};
use kg_domain::{
    ANNOTATIONS_PER_THREAD_MAX, AnnotationKind, DiffAnnotation, DiffLine, DiffOp, DiffScope,
    DiffSide, OpError, OpResult, ThreadId,
};
use kg_kit::component::{ActiveTheme as _, h_flex, v_flex};

use super::lines::fold_key;
use super::rows::ReviewRow;
use crate::design::{Button, SpaceStep, space};
use crate::kagan::Kagan;
use crate::kagan::right::Tab;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

#[derive(Default)]
pub(in crate::kagan) struct AgentAnnotations {
    by_thread: BTreeMap<ThreadId, Vec<DiffAnnotation>>,
    next: u64,
}

impl AgentAnnotations {
    fn insert(
        &mut self,
        thread: &ThreadId,
        mut annotation: DiffAnnotation,
    ) -> Result<DiffAnnotation, OpError> {
        let list = self.by_thread.entry(thread.clone()).or_default();
        if list.len() >= ANNOTATIONS_PER_THREAD_MAX {
            return Err(OpError::Invalid(format!(
                "a thread holds at most {ANNOTATIONS_PER_THREAD_MAX} agent annotations"
            )));
        }
        self.next += 1;
        annotation.id = format!("ann_{}", self.next);
        list.push(annotation.clone());
        Ok(annotation)
    }

    fn list(
        &self,
        thread: &ThreadId,
        scope: Option<DiffScope>,
        path: Option<&str>,
    ) -> Vec<DiffAnnotation> {
        self.by_thread
            .get(thread)
            .map_or_else(Vec::new, |annotations| {
                annotations
                    .iter()
                    .filter(|annotation| {
                        scope.is_none_or(|scope| annotation.scope == scope)
                            && path.is_none_or(|path| annotation.path == path)
                    })
                    .cloned()
                    .collect()
            })
    }

    fn clear(&mut self, thread: &ThreadId, id: Option<&str>, path: Option<&str>, all: bool) {
        let Some(annotations) = self.by_thread.get_mut(thread) else {
            return;
        };
        if all {
            annotations.clear();
        } else {
            annotations.retain(|annotation| {
                !(id.is_some_and(|id| annotation.id == id)
                    || path.is_some_and(|path| annotation.path == path))
            });
        }
        if annotations.is_empty() {
            self.by_thread.remove(thread);
        }
    }

    fn for_line(
        &self,
        thread: &ThreadId,
        scope: DiffScope,
        path: &str,
        side: DiffSide,
        number: u32,
    ) -> Vec<DiffAnnotation> {
        self.by_thread
            .get(thread)
            .map_or_else(Vec::new, |annotations| {
                annotations
                    .iter()
                    .filter(|annotation| {
                        annotation.scope == scope
                            && annotation.path == path
                            && annotation.side == side
                            && annotation.end == number
                    })
                    .cloned()
                    .collect()
            })
    }

    pub(super) fn count(&self, thread: &ThreadId, scope: DiffScope, path: &str) -> usize {
        self.by_thread.get(thread).map_or(0, |annotations| {
            annotations
                .iter()
                .filter(|annotation| annotation.scope == scope && annotation.path == path)
                .count()
        })
    }
}

impl Kagan {
    pub(crate) fn diff_op(
        &mut self,
        op: DiffOp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<OpResult, OpError> {
        match op {
            op @ DiffOp::Open { .. } => self.open_diff(op, window, cx),
            DiffOp::Annotate {
                thread_id,
                scope,
                path,
                line,
                end,
                side,
                kind,
                body,
            } => {
                let annotation = DiffAnnotation {
                    id: String::new(),
                    scope,
                    path,
                    side,
                    start: line,
                    end: end.unwrap_or(line),
                    kind,
                    body,
                };
                let saved = self.agent_annotations.insert(&thread_id, annotation)?;
                cx.notify();
                Ok(OpResult::DiffAnnotation(saved))
            }
            DiffOp::Annotations {
                thread_id,
                scope,
                path,
            } => Ok(OpResult::DiffAnnotations(self.agent_annotations.list(
                &thread_id,
                scope,
                path.as_deref(),
            ))),
            DiffOp::Clear {
                thread_id,
                id,
                path,
                all,
            } => {
                self.agent_annotations
                    .clear(&thread_id, id.as_deref(), path.as_deref(), all);
                cx.notify();
                Ok(OpResult::Done)
            }
            DiffOp::List { .. } | DiffOp::Show { .. } | DiffOp::Commits { .. } => Err(
                OpError::Invalid("this diff op does not use the window".into()),
            ),
        }
    }

    fn open_diff(
        &mut self,
        op: DiffOp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<OpResult, OpError> {
        let DiffOp::Open {
            thread_id,
            scope,
            base,
            rev,
            worktree,
            path,
            line,
            side,
        } = op
        else {
            return Err(OpError::Invalid("not an open".into()));
        };
        if self.shown_thread(cx).as_ref() != Some(&thread_id) {
            self.select(thread_id.clone(), window, cx);
        }
        let scope_changed = scope.is_some_and(|scope| scope != self.changes.scope);
        let filter_changed = scope_changed
            || base
                .as_ref()
                .is_some_and(|base| self.changes.base.as_deref() != Some(base.as_str()))
            || rev
                .as_ref()
                .is_some_and(|rev| self.changes.rev.as_deref() != Some(rev.as_str()))
            || worktree
                .as_ref()
                .is_some_and(|worktree| self.changes.worktree.as_ref() != Some(worktree));
        if let Some(scope) = scope {
            self.set_scope(scope, cx);
        }
        if let Some(base) = base {
            self.changes.base = Some(base);
        }
        if let Some(rev) = rev {
            self.changes.rev = Some(rev);
        }
        if let Some(worktree) = worktree {
            self.changes.worktree = Some(worktree);
        }
        if filter_changed {
            if scope_changed {
                if self.screen.review().is_some() {
                    self.refresh_review(cx);
                }
            } else if self.screen.review().is_some() {
                self.retarget_review(cx);
            }
            self.load_changes(cx);
        }
        if let Some(path) = path {
            let reuse = self
                .screen
                .review()
                .is_some_and(|review| review.thread == thread_id && review.path == path);
            if !reuse {
                let target = self.changes.file_target(&path);
                self.open_review(target, window, cx);
            }
            if let Some(review) = self.screen.review_mut()
                && let Some(line) = line
            {
                review.pending_scroll = Some((side.unwrap_or(DiffSide::New), line));
            }
            self.resolve_review_scroll(cx);
        } else {
            self.show_right_tab(Tab::Changes, window, cx);
            self.load_changes(cx);
        }
        Ok(OpResult::Done)
    }

    fn retarget_review(&mut self, cx: &mut Context<Self>) {
        let Some((thread, scope, path, renamed)) = self.screen.review().map(|review| {
            (
                review.thread.clone(),
                review.scope,
                review.path.clone(),
                review.renamed_from.clone(),
            )
        }) else {
            return;
        };
        let draft = self.review_drafts.active(&thread, scope, &path);
        if let Some(review) = self.screen.review_mut() {
            review.retarget(scope, path, renamed, draft);
        }
        self.refresh_review(cx);
    }

    pub(super) fn resolve_review_scroll(&mut self, cx: &mut Context<Self>) {
        let Some((side, line)) = self
            .screen
            .review()
            .and_then(|review| review.pending_scroll)
        else {
            return;
        };
        let side_by_side = self.review_side_by_side(cx);
        let Some(review) = self.screen.review_mut() else {
            return;
        };
        let found = review
            .rows
            .iter()
            .enumerate()
            .find_map(|(index, row)| match row {
                ReviewRow::Line {
                    line: candidate, ..
                } if number_on(candidate, side) == Some(line) => Some((index, None)),
                ReviewRow::Fold { lines }
                    if lines
                        .iter()
                        .any(|candidate| number_on(candidate, side) == Some(line)) =>
                {
                    Some((index, fold_key(lines)))
                }
                _ => None,
            });
        let Some((row, fold)) = found else {
            return;
        };
        if let Some(key) = fold {
            review.expanded.insert(key);
        }
        review.pending_scroll = None;
        review.cursor = Some((side, line));
        review.anchor = Some((side, line));
        let row = if side_by_side {
            super::split::split_row_of(&review.rows, row).unwrap_or(row)
        } else {
            row
        };
        review.scroll.scroll_to_item(row);
        cx.notify();
    }

    pub(super) fn annotation_card(
        annotation: &DiffAnnotation,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (kind_name, kind_color) = match annotation.kind {
            AnnotationKind::Note => ("Note", cx.theme().info),
            AnnotationKind::Warn => ("Warn", cx.theme().warning),
            AnnotationKind::Issue => ("Issue", cx.theme().danger),
        };
        let reply = {
            let target = annotation.clone();
            Button::secondary(
                format!("review-annotation-reply-{}", annotation.id),
                "Reply",
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.begin_comment(target.side, target.start, target.end, window, cx);
            }))
        };
        let dismiss = {
            let id = annotation.id.clone();
            Button::secondary(
                format!("review-annotation-dismiss-{}", annotation.id),
                "Dismiss",
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let Some(thread) = this.screen.review().map(|review| review.thread.clone()) else {
                    return;
                };
                this.agent_annotations
                    .clear(&thread, Some(&id), None, false);
                cx.notify();
            }))
        };
        v_flex()
            .id(ElementId::Name(
                format!("review-annotation-{}", annotation.id).into(),
            ))
            .ui_observe_as(Facts::label(
                format!("Agent {kind_name}"),
                annotation.body.clone(),
            ))
            .w_full()
            .min_w_0()
            .gap(px(space(SpaceStep::Xs, cx)))
            .p(px(space(SpaceStep::Xs, cx)))
            .border_1()
            .border_color(kind_color)
            .rounded(cx.theme().radius)
            .bg(cx.theme().secondary)
            .child(
                h_flex()
                    .items_center()
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .child(
                        div()
                            .px(px(space(SpaceStep::Xs, cx)))
                            .py(px(space(SpaceStep::Xs, cx) / 2.))
                            .bg(kind_color)
                            .text_color(cx.theme().background)
                            .type_caption(cx)
                            .child("Agent"),
                    )
                    .child(
                        div()
                            .type_caption(cx)
                            .text_color(kind_color)
                            .child(kind_name),
                    ),
            )
            .child(div().min_w_0().type_body(cx).child(annotation.body.clone()))
            .child(
                h_flex()
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .child(reply)
                    .child(dismiss),
            )
            .into_any_element()
    }

    fn annotations_at(&self, side: DiffSide, number: u32) -> Vec<DiffAnnotation> {
        let Some(review) = self.screen.review() else {
            return Vec::new();
        };
        self.agent_annotations
            .for_line(&review.thread, review.scope, &review.path, side, number)
    }

    fn annotation_list(annotations: Vec<DiffAnnotation>, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .w_full()
            .min_w_0()
            .gap(px(space(SpaceStep::Xs, cx)))
            .pl(super::lines::gutter())
            .children(
                annotations
                    .into_iter()
                    .map(|annotation| Self::annotation_card(&annotation, cx)),
            )
            .into_any_element()
    }

    pub(super) fn inline_annotations(
        &self,
        side: DiffSide,
        number: u32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(review) = self.screen.review() else {
            return div().into_any_element();
        };
        let annotations = self.annotations_at(side, number);
        if annotations.is_empty() {
            return div().into_any_element();
        }
        v_flex()
            .relative()
            .left(-review.scroll.offset().x)
            .w(review.scroll.bounds().size.width)
            .child(Self::annotation_list(annotations, cx))
            .into_any_element()
    }

    pub(super) fn annotations_under(
        &self,
        side: DiffSide,
        number: u32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let annotations = self.annotations_at(side, number);
        if annotations.is_empty() {
            return div().into_any_element();
        }
        Self::annotation_list(annotations, cx)
    }
}

fn number_on(line: &DiffLine, side: DiffSide) -> Option<u32> {
    match side {
        DiffSide::Old => line.old,
        DiffSide::New => line.new,
    }
}

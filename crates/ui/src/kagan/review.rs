mod actions {
    use super::{
        FindInDiff, Kagan, NextChange, NextFile, PrevChange, PrevFile, ToggleSplit, ToggleWrap,
    };
    use crate::design::{Checkbox, IconButton, SpaceScale as _, fixed};
    use crate::kagan::controls::{bound_keys, bound_strokes, control};
    use crate::kagan::review::model::Review;
    use crate::ui_registry::Facts;
    use gpui::{
        Action, AnyElement, App, ClickEvent, Context, ElementId, FocusHandle, IntoElement,
        Keystroke, ParentElement as _, Styled as _, Window, div, px,
    };
    use kg_kit::component::menu::PopupMenuItem;
    use kg_kit::component::{ActiveTheme as _, h_flex};
    use kg_kit::icons::IconName;
    impl Kagan {
        pub(super) fn review_actions(&self, review: &Review, cx: &mut Context<Self>) -> AnyElement {
            let viewed = self.is_viewed(&review.path, cx);
            let focus = &review.focus;
            h_flex()
                .flex_none()
                .items_center()
                .gap_sm(cx)
                .child(control(
                    "review-viewed",
                    Facts {
                        selected: Some(viewed),
                        ..Facts::button("Viewed")
                    },
                    Checkbox::new("checkbox-review-viewed")
                        .label("Viewed")
                        .checked(viewed)
                        .disabled(self.changes.viewed_checking.is_none())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_viewed(cx);
                            this.focus_review(window, cx);
                        })),
                ))
                .child(preview_button(cx))
                .child(div().w_px().h(px(fixed::RULE_HEIGHT)).bg(cx.theme().border))
                .child(
                    h_flex()
                        .child(tool(
                            "review-prev-file",
                            IconName::ChevronLeft,
                            "Previous file",
                            focus,
                            PrevFile,
                            cx,
                        ))
                        .child(tool(
                            "review-next-file",
                            IconName::ChevronRight,
                            "Next file",
                            focus,
                            NextFile,
                            cx,
                        )),
                )
                .child(
                    h_flex()
                        .child(tool(
                            "review-previous",
                            IconName::ChevronUp,
                            "Previous change",
                            focus,
                            PrevChange,
                            cx,
                        ))
                        .child(tool(
                            "review-next",
                            IconName::ChevronDown,
                            "Next change",
                            focus,
                            NextChange,
                            cx,
                        )),
                )
                .children((!self.review_narrow()).then(|| split_control(self, focus, cx)))
                .child(more_menu(self, review, cx))
                .into_any_element()
        }
    }
    fn more_menu(kagan: &Kagan, review: &Review, cx: &mut Context<Kagan>) -> AnyElement {
        let focus = review.focus.clone();
        let wrap = kagan.layout.review.wrap;
        let tree = review.tree_shown;
        let find_keys = bound_strokes(&FindInDiff, cx);
        let wrap_keys = bound_strokes(&ToggleWrap, cx);
        let owner = cx.entity().downgrade();
        let find_focus = focus.clone();
        let wrap_focus = focus.clone();
        control(
            "review-more",
            Facts::button("More review options"),
            IconButton::new(
                "button-review-more",
                IconName::Ellipsis,
                "More review options",
            )
            .tooltip("Find, wrap lines, files")
            .menu(move |menu, _, _| {
                let find = {
                    let focus = find_focus.clone();
                    move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                        window.focus(&focus, cx);
                        window.dispatch_action(Box::new(FindInDiff), cx);
                    }
                };
                let wrap_lines = {
                    let focus = wrap_focus.clone();
                    move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                        window.focus(&focus, cx);
                        window.dispatch_action(Box::new(ToggleWrap), cx);
                    }
                };
                let open_files = {
                    let owner = owner.clone();
                    let focus = focus.clone();
                    move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                        _ = owner.update(cx, |this, cx| {
                            if let Some(review) = this.screen.review_mut() {
                                review.tree_shown = !review.tree_shown;
                            }
                            window.focus(&focus, cx);
                            cx.notify();
                        });
                    }
                };
                menu.item(more_item(
                    "review-find",
                    "Find",
                    find_keys.clone(),
                    None,
                    find,
                ))
                .item(more_item(
                    "review-wrap-action",
                    "Wrap lines",
                    wrap_keys.clone(),
                    Some(wrap),
                    wrap_lines,
                ))
                .item(more_item(
                    "review-files-action",
                    "Files",
                    Vec::new(),
                    Some(tree),
                    open_files,
                ))
            }),
        )
        .into_any_element()
    }
    fn more_item(
        id: &'static str,
        label: &'static str,
        keys: Vec<Keystroke>,
        checked: Option<bool>,
        run: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> PopupMenuItem {
        let item = PopupMenuItem::element(move |_, cx| {
            crate::kagan::controls::menu_item_kbd(
                ElementId::Name(id.into()),
                label,
                keys.clone(),
                cx,
            )
        })
        .on_click(move |event, window, cx| run(event, window, cx));
        match checked {
            Some(checked) => item.checked(checked),
            None => item,
        }
    }
    fn split_control(kagan: &Kagan, focus: &FocusHandle, cx: &mut Context<Kagan>) -> AnyElement {
        let keys = bound_keys(&ToggleSplit, cx);
        let (label, tooltip) = if !kagan.layout.review.split {
            ("Side by side", format!("Side by side ({keys})"))
        } else if kagan.review_side_by_side(cx) {
            ("Inline", format!("Inline ({keys})"))
        } else {
            (
                "Inline",
                format!("Too narrow for side by side, showing inline ({keys})"),
            )
        };
        let mut button = IconButton::new("button-review-split", IconName::Columns2, label)
            .tooltip(tooltip)
            .on_click({
                let focus = focus.clone();
                move |_, window, cx| {
                    window.focus(&focus, cx);
                    window.dispatch_action(Box::new(ToggleSplit), cx);
                }
            });
        if kagan.layout.review.split {
            button = button.selected();
        }
        control(
            "review-split",
            Facts {
                selected: Some(kagan.layout.review.split),
                ..Facts::button(label)
            },
            button,
        )
        .into_any_element()
    }
    fn preview_button(cx: &mut Context<Kagan>) -> AnyElement {
        control(
            "review-preview",
            Facts::button("Preview"),
            IconButton::new("button-review-preview", IconName::Eye, "Preview").on_click(
                cx.listener(|this, _, window, cx| {
                    this.preview_review(window, cx);
                }),
            ),
        )
        .into_any_element()
    }
    pub(super) fn tool<A: Action + Clone>(
        id: &'static str,
        icon: IconName,
        label: &'static str,
        focus: &FocusHandle,
        action: A,
        cx: &App,
    ) -> AnyElement {
        let keys = bound_keys(&action, cx);
        let tooltip = if keys.is_empty() {
            label.to_owned()
        } else {
            format!("{label} ({keys})")
        };
        let focus = focus.clone();
        control(
            id,
            Facts::button(label),
            IconButton::new(format!("button-{id}"), icon, label)
                .tooltip(tooltip)
                .on_click(move |event, window, cx| {
                    if matches!(event, ClickEvent::Mouse(_)) {
                        window.focus(&focus, cx);
                    }
                    window.dispatch_action(action.boxed_clone(), cx);
                }),
        )
        .into_any_element()
    }
}
mod annotations {
    use super::lines::fold_key;
    use super::rows::ReviewRow;
    use crate::design::{Button, SpaceStep, space};
    use crate::kagan::Kagan;
    use crate::kagan::review::model::{AgentAnnotations, FileAnnotations, ThreadAnnotations};
    #[cfg(feature = "desktop")]
    use crate::kagan::right::Tab;
    use crate::theme::TypeScale as _;
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    #[cfg(feature = "desktop")]
    use gpui::Window;
    use gpui::{
        AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
        Styled as _, div, px,
    };
    #[cfg(feature = "desktop")]
    use kg_domain::{ANNOTATIONS_PER_THREAD_MAX, DiffOp, OpError, OpResult};
    use kg_domain::{AnnotationKind, DiffAnnotation, DiffLine, DiffScope, DiffSide, ThreadId};
    use kg_kit::component::{ActiveTheme as _, h_flex, v_flex};
    use std::collections::HashMap;
    impl FileAnnotations {
        fn add(&mut self, annotation: &DiffAnnotation, index: usize) {
            self.count += 1;
            self.by_line
                .entry((annotation.side, annotation.end))
                .or_default()
                .push(index);
        }
    }
    impl ThreadAnnotations {
        fn rebuild(&mut self) {
            let mut by_file: HashMap<DiffScope, HashMap<String, FileAnnotations>> = HashMap::new();
            for (index, annotation) in self.annotations.iter().enumerate() {
                by_file
                    .entry(annotation.scope)
                    .or_default()
                    .entry(annotation.path.clone())
                    .or_default()
                    .add(annotation, index);
            }
            self.by_file = by_file;
        }
    }
    impl AgentAnnotations {
        #[cfg(feature = "desktop")]
        fn insert(
            &mut self,
            thread: &ThreadId,
            mut annotation: DiffAnnotation,
        ) -> Result<DiffAnnotation, OpError> {
            let list = self.by_thread.entry(thread.clone()).or_default();
            if list.annotations.len() >= ANNOTATIONS_PER_THREAD_MAX {
                return Err(OpError::Invalid(format!(
                    "a thread holds at most {ANNOTATIONS_PER_THREAD_MAX} agent annotations"
                )));
            }
            self.next += 1;
            annotation.id = format!("ann_{}", self.next);
            let index = list.annotations.len();
            list.by_file
                .entry(annotation.scope)
                .or_default()
                .entry(annotation.path.clone())
                .or_default()
                .add(&annotation, index);
            list.annotations.push(annotation.clone());
            Ok(annotation)
        }
        #[cfg(feature = "desktop")]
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
                        .annotations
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
            if all {
                self.by_thread.remove(thread);
                return;
            }
            let empty = {
                let Some(thread_annotations) = self.by_thread.get_mut(thread) else {
                    return;
                };
                thread_annotations.annotations.retain(|annotation| {
                    !(id.is_some_and(|id| annotation.id == id)
                        || path.is_some_and(|path| annotation.path == path))
                });
                if !thread_annotations.annotations.is_empty() {
                    thread_annotations.rebuild();
                }
                thread_annotations.annotations.is_empty()
            };
            if empty {
                self.by_thread.remove(thread);
            }
        }
        fn for_line<'a>(
            &'a self,
            thread: &ThreadId,
            scope: DiffScope,
            path: &str,
            side: DiffSide,
            number: u32,
        ) -> impl Iterator<Item = &'a DiffAnnotation> + use<'a> {
            let thread_annotations = self.by_thread.get(thread);
            let indices = thread_annotations
                .and_then(|thread| thread.by_file.get(&scope))
                .and_then(|files| files.get(path))
                .and_then(|file| file.by_line.get(&(side, number)));
            let annotations: &[DiffAnnotation] =
                thread_annotations.map_or(&[][..], |thread| thread.annotations.as_slice());
            indices
                .into_iter()
                .flatten()
                .map(move |&index| &annotations[index])
        }
        pub(super) fn count(&self, thread: &ThreadId, scope: DiffScope, path: &str) -> usize {
            self.by_thread
                .get(thread)
                .and_then(|thread| thread.by_file.get(&scope))
                .and_then(|files| files.get(path))
                .map_or(0, |file| file.count)
        }
    }
    impl Kagan {
        #[cfg(feature = "desktop")]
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
        #[cfg(feature = "desktop")]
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
                self.set_scope(scope);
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
            if filter_changed && self.screen.review().is_some() {
                self.retarget_review(cx);
            }
            if path.is_none() {
                self.show_right_tab(Tab::Changes, window, cx);
            }
            if filter_changed || path.is_none() {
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
            }
            Ok(OpResult::Done)
        }
        #[cfg(feature = "desktop")]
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
            let worktree = self.changes.worktree.clone();
            if let Some(review) = self.screen.review_mut() {
                if let Some(worktree) = worktree {
                    review.worktree = Some(worktree);
                }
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
            let mut virtual_rows = self.review_virtual_rows(cx);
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
                virtual_rows = false;
            }
            review.pending_scroll = None;
            review.cursor = Some((side, line));
            review.anchor = Some((side, line));
            let row = if side_by_side {
                super::split::split_row_in(&review.split, row).unwrap_or(row)
            } else {
                row
            };
            review.scroll_to(row, virtual_rows, false);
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
                let (side, start, end) = (annotation.side, annotation.start, annotation.end);
                Button::secondary(
                    format!("review-annotation-reply-{}", annotation.id),
                    "Reply",
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.begin_comment(side, start, end, window, cx);
                }))
            };
            let dismiss = {
                let id = annotation.id.clone();
                Button::secondary(
                    format!("review-annotation-dismiss-{}", annotation.id),
                    "Dismiss",
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let Some(thread) = this.screen.review().map(|review| review.thread.clone())
                    else {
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
        fn annotations_at(
            &self,
            side: DiffSide,
            number: u32,
        ) -> impl Iterator<Item = &DiffAnnotation> + '_ {
            self.screen.review().into_iter().flat_map(move |review| {
                self.agent_annotations.for_line(
                    &review.thread,
                    review.scope,
                    &review.path,
                    side,
                    number,
                )
            })
        }
        fn annotation_list<'a>(
            annotations: impl Iterator<Item = &'a DiffAnnotation>,
            cx: &mut Context<Self>,
        ) -> AnyElement {
            v_flex()
                .w_full()
                .min_w_0()
                .gap(px(space(SpaceStep::Xs, cx)))
                .pl(super::lines::gutter())
                .children(annotations.map(|annotation| Self::annotation_card(annotation, cx)))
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
            let mut annotations = self.annotations_at(side, number).peekable();
            if annotations.peek().is_none() {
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
            let mut annotations = self.annotations_at(side, number).peekable();
            if annotations.peek().is_none() {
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
}
mod comment {
    use super::Kagan;
    use crate::design::{IconButton, SpaceScale as _, SpaceStep, geometry::review, space};
    use crate::kagan::review::model::{Draft, Drafts};
    use crate::kagan::screen::state::Shown;
    use crate::theme::TypeScale as _;
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::prelude::FluentBuilder as _;
    use gpui::{
        AnyElement, AppContext as _, Context, Focusable as _, InteractiveElement as _, IntoElement,
        ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px,
    };
    use kg_domain::{DiffNote, DiffScope, DiffSide, ThreadId, format_notes};
    use kg_kit::component::input::{InputEvent, Textarea, TextareaState};
    use kg_kit::component::scroll::ScrollableElement as _;
    use kg_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
    use kg_kit::icons::IconName;
    fn comment_row() -> gpui::Rems {
        gpui::rems(review::COMMENT_ROW_REMS)
    }
    impl Drafts {
        #[cfg(test)]
        pub(in crate::kagan) fn save(&mut self, thread: &ThreadId, note: DiffNote) {
            self.0.entry(thread.clone()).or_default().add_saved(note);
        }
        #[cfg(test)]
        pub(in crate::kagan) fn count(&self, thread: &ThreadId) -> usize {
            self.0.get(thread).map_or(0, |notes| notes.saved.len())
        }
        #[cfg(test)]
        pub(in crate::kagan) fn sides(&self, thread: &ThreadId) -> Vec<(DiffSide, u32)> {
            self.0.get(thread).map_or_default(|notes| {
                notes
                    .saved
                    .iter()
                    .map(|note| (note.side, note.end))
                    .collect()
            })
        }
        pub(in crate::kagan) fn active(
            &self,
            thread: &ThreadId,
            scope: DiffScope,
            path: &str,
        ) -> Option<usize> {
            self.0
                .get(thread)?
                .pending
                .iter()
                .rposition(|draft| draft.note.scope == scope && draft.note.path == path)
        }
        #[cfg(test)]
        pub(in crate::kagan) fn pending(&self, thread: &ThreadId) -> Option<DiffNote> {
            self.0
                .get(thread)?
                .pending
                .last()
                .map(|draft| draft.note.clone())
        }
    }
    fn line_label(note: &DiffNote) -> String {
        let lines = if note.start == note.end {
            note.start.to_string()
        } else {
            format!("{}–{}", note.start, note.end)
        };
        if note.side == DiffSide::Old {
            format!("old {lines}")
        } else {
            lines
        }
    }
    impl Kagan {
        pub(super) fn begin_comment(
            &mut self,
            side: DiffSide,
            start: u32,
            end: u32,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let Some(review) = self.screen.review_mut() else {
                return;
            };
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .placeholder("Write a comment")
                    .submit_on_enter(true)
            });
            let watch = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
                if matches!(
                    event,
                    InputEvent::PressEnter {
                        shift: false,
                        secondary: false
                    }
                ) {
                    this.add_comment(window, cx);
                }
            });
            window.focus(&input.focus_handle(cx), cx);
            let notes = self
                .review_drafts
                .0
                .entry(review.thread.clone())
                .or_default();
            review.draft = Some(notes.pending.len());
            notes.pending.push(Draft {
                input,
                _watch: watch,
                note: DiffNote {
                    scope: review.scope,
                    rev: (review.scope == DiffScope::Commit).then(|| "HEAD".to_owned()),
                    path: review.path.clone(),
                    side,
                    start,
                    end,
                    text: String::new(),
                },
            });
            cx.notify();
        }
        pub(super) fn add_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let Some(review) = self.screen.review_mut() else {
                return;
            };
            let Some(index) = review.draft else {
                return;
            };
            let Some(notes) = self.review_drafts.0.get_mut(&review.thread) else {
                return;
            };
            let Some(draft) = notes.pending.get(index) else {
                return;
            };
            let text = draft.input.read(cx).value().trim().to_owned();
            if text.is_empty() {
                return;
            }
            let mut note = notes.pending.remove(index).note;
            note.text = text;
            notes.add_saved(note);
            review.draft = None;
            window.focus(&review.focus, cx);
            cx.notify();
        }
        pub(super) fn send_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let Some(review) = self.screen.review() else {
                return;
            };
            let thread = review.thread.clone();
            let notes = self
                .review_drafts
                .0
                .get(&thread)
                .map_or_default(|notes| notes.saved.clone());
            if notes.is_empty() {
                return;
            }
            let text = clean(&format_notes(&notes));
            self.leave_review(window, cx);
            let sent = match self.screen.shown().clone() {
                Shown::Thread(agent) => {
                    Some(agent.update(cx, |agent, cx| agent.paste_after_fit(text, cx)))
                }
                Shown::Chat(view) => {
                    view.update(cx, |view, cx| view.paste_review(&text, window, cx));
                    Some(gpui::Task::ready(true))
                }
                Shown::Nothing | Shown::Start(_) => None,
            };
            let Some(sent) = sent else {
                return;
            };
            cx.spawn(async move |this, cx| {
                if !sent.await {
                    return;
                }
                _ = this.update(cx, |this, _| {
                    if let Some(saved) = this.review_drafts.0.get_mut(&thread)
                        && saved.saved == notes
                    {
                        saved.clear_saved();
                    }
                });
            })
            .detach();
        }
        pub(super) fn inline_comments(
            &self,
            side: DiffSide,
            number: u32,
            cx: &mut Context<Self>,
        ) -> AnyElement {
            let Some(review) = self.screen.review() else {
                return div().into_any_element();
            };
            let Some(notes) = self.notes(side, number, cx) else {
                return div().into_any_element();
            };
            v_flex()
                .relative()
                .left(-review.scroll.offset().x)
                .w(review.scroll.bounds().size.width)
                .pl(super::lines::gutter())
                .child(notes)
                .into_any_element()
        }
        pub(super) fn comments_under(
            &self,
            side: DiffSide,
            number: u32,
            cx: &mut Context<Self>,
        ) -> AnyElement {
            let Some(notes) = self.notes(side, number, cx) else {
                return div().into_any_element();
            };
            v_flex()
                .w_full()
                .min_w_0()
                .pl(super::lines::gutter())
                .child(notes)
                .into_any_element()
        }
        fn notes(&self, side: DiffSide, number: u32, cx: &mut Context<Self>) -> Option<AnyElement> {
            let review = self.screen.review()?;
            let notes = self.review_drafts.0.get(&review.thread)?;
            let draft = review
                .draft
                .and_then(|index| notes.pending.get(index))
                .filter(|draft| {
                    draft.note.scope == review.scope
                        && draft.note.path == review.path
                        && draft.note.side == side
                        && draft.note.end == number
                });
            let indices = notes.saved_for(review.scope, &review.path, side, number);
            if draft.is_none() && indices.is_empty() {
                return None;
            }
            let mut list = v_flex();
            for &index in indices {
                let Some(note) = notes.saved.get(index) else {
                    continue;
                };
                let label = line_label(note);
                list = list.child(
                    h_flex()
                        .h(comment_row())
                        .gap_sm(cx)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_ellipsis()
                                .child(format!("{label}: {}", note.text)),
                        )
                        .child(crate::kagan::controls::control(
                            gpui::ElementId::Name(format!("review-remove-{index}").into()),
                            Facts::button("Remove comment"),
                            IconButton::new(
                                format!("button-review-remove-{index}"),
                                IconName::X,
                                "Remove comment",
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(review) = this.screen.review()
                                        && let Some(notes) =
                                            this.review_drafts.0.get_mut(&review.thread)
                                    {
                                        notes.remove_saved(index);
                                    }
                                    cx.notify();
                                },
                            )),
                        )),
                );
            }
            let mut panel = v_flex().gap(px(space(SpaceStep::Xs, cx))).child(
                div()
                    .max_h(comment_row() * 3.)
                    .ui_container()
                    .overflow_y_scrollbar()
                    .id(gpui::ElementId::Name(
                        format!("review-comment-list-{side:?}-{number}").into(),
                    ))
                    .child(list),
            );
            if let Some(draft) = draft {
                panel = panel.child(Self::comment_draft(draft, cx));
            }
            Some(panel.into_any_element())
        }
        fn comment_draft(draft: &Draft, cx: &mut Context<Self>) -> AnyElement {
            let input = &draft.input;
            let label = line_label(&draft.note);
            let line = format!("Comment on line {label} for the agent · Enter to add");
            v_flex()
                .key_context(super::DRAFT)
                .gap(px(space(SpaceStep::Xs, cx)))
                .child(
                    div()
                        .id(gpui::ElementId::Name("review-draft-line".into()))
                        .ui_observe_as(Facts::label("Comment line", line.clone()))
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(line),
                )
                .child(
                    div()
                        .id("review-comment-input")
                        .ui_observe_as(Facts {
                            role: gpui::Role::TextInput,
                            value: Some(input.read(cx).value().to_string().into()),
                            focus: Some(input.focus_handle(cx)),
                            ..Facts::button("Comment")
                        })
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .child(
                            Textarea::new(input)
                                .text_size(gpui::px(crate::theme::type_body(cx)))
                                .small(),
                        ),
                )
                .child(
                    h_flex()
                        .gap_sm(cx)
                        .child(
                            crate::design::Button::secondary("review-cancel-comment", "Cancel")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.cancel_comment(window, cx);
                                })),
                        )
                        .child(
                            crate::design::Button::secondary("review-add-comment", "Add comment")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.add_comment(window, cx);
                                })),
                        ),
                )
                .into_any_element()
        }
        pub(super) fn cancel_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            if let Some(review) = self.screen.review_mut()
                && let Some(index) = review.draft.take()
                && let Some(notes) = self.review_drafts.0.get_mut(&review.thread)
                && index < notes.pending.len()
            {
                notes.pending.remove(index);
            }
            self.focus_review(window, cx);
            cx.notify();
        }
        pub(super) fn draft_focused(&self, window: &Window, cx: &Context<Self>) -> bool {
            self.screen
                .review()
                .and_then(|review| {
                    self.review_drafts
                        .0
                        .get(&review.thread)
                        .and_then(|notes| review.draft.and_then(|index| notes.pending.get(index)))
                })
                .is_some_and(|draft| draft.input.focus_handle(cx).is_focused(window))
        }
        fn undo_discard(cx: &mut Context<Self>) -> AnyElement {
            crate::design::Button::secondary("review-undo-discard", "Undo")
                .accessible_name("Undo discard")
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(review) = this.screen.review()
                        && let Some(notes) = this.review_drafts.0.get_mut(&review.thread)
                    {
                        notes.restore_discarded();
                    }
                    cx.notify();
                }))
                .into_any_element()
        }
        pub(super) fn review_comments(&self, cx: &mut Context<Self>) -> AnyElement {
            let Some(review) = self.screen.review() else {
                return div().into_any_element();
            };
            let panel = v_flex()
                .border_t_1()
                .border_color(cx.theme().border)
                .gap(px(space(SpaceStep::Xs, cx)));
            let notes = self.review_drafts.0.get(&review.thread);
            let count = notes.map_or(0, |notes| notes.saved.len());
            let files = notes.map_or(0, |notes| {
                notes
                    .saved
                    .iter()
                    .map(|note| &note.path)
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
            });
            let hint = if count == 0 {
                "Add a comment to send. Hover a line and click +, or press C on the gutter."
                    .to_owned()
            } else {
                format!(
                    "{count} {} in {files} {}",
                    if count == 1 { "comment" } else { "comments" },
                    if files == 1 { "file" } else { "files" }
                )
            };
            let can_undo = notes.is_some_and(|notes| !notes.discarded.is_empty());
            let link = self
                .record(&review.thread, cx)
                .map_or(kg_domain::Link::Terminal, |thread| thread.link);
            panel
                .child(
                    v_flex()
                        .flex_none()
                        .w_full()
                        .min_w_0()
                        .px(px(space(SpaceStep::Md, cx)))
                        .py(px(space(SpaceStep::Sm, cx)))
                        .gap(px(space(SpaceStep::Xs, cx)))
                        .child(
                            div()
                                .id("review-comment-hint")
                                .ui_container()
                                .aria_label(hint.clone())
                                .type_caption(cx)
                                .text_color(cx.theme().muted_foreground)
                                .child(hint),
                        )
                        .child(Self::review_footer_actions(count, can_undo, link, cx)),
                )
                .into_any_element()
        }
        fn review_footer_actions(
            count: usize,
            can_undo: bool,
            link: kg_domain::Link,
            cx: &mut Context<Self>,
        ) -> AnyElement {
            let undo = Self::undo_discard(cx);
            let mut discard =
                crate::design::Button::secondary("review-discard", "Discard comments");
            if count == 0 {
                discard = discard.disabled("Add a comment first.");
            } else {
                discard = discard
                    .tooltip("Discard review comments")
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(review) = this.screen.review()
                            && let Some(notes) = this.review_drafts.0.get_mut(&review.thread)
                        {
                            notes.discard_saved();
                        }
                        cx.notify();
                    }));
            }
            let send_text = send_label(count, link);
            let send = if count == 0 {
                crate::design::Button::secondary("review-send", send_text)
                    .disabled("Add a comment first.")
            } else {
                crate::design::Button::primary("review-send", send_text)
                    .tooltip(match link {
                        kg_domain::Link::Acp => "Paste review comments into this thread's chat",
                        kg_domain::Link::Terminal => {
                            "Paste review comments into this thread's terminal"
                        }
                    })
                    .on_click(cx.listener(|this, _, window, cx| this.send_review(window, cx)))
            };
            h_flex()
                .gap_sm(cx)
                .justify_end()
                .when(can_undo, |row| row.child(undo))
                .child(discard)
                .child(send)
                .into_any_element()
        }
    }
    fn send_label(count: usize, link: kg_domain::Link) -> String {
        let to = match link {
            kg_domain::Link::Acp => "chat",
            kg_domain::Link::Terminal => "terminal",
        };
        if count == 0 {
            format!("Send review to {to}")
        } else {
            format!("Send review to {to} ({count})")
        }
    }
    fn clean(text: &str) -> String {
        text.chars()
            .filter(|c| !c.is_control() || c.is_whitespace())
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }
}
mod lines {
    use super::Kagan;
    use super::rows::ReviewRow;
    use crate::design::{FOCUS_WIDTH, SpaceStep, alpha, fixed, geometry::review, space};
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
            let selected = self.screen.review().is_some_and(|review| {
                review.selecting.is_some() || review.match_row == Some(index)
            });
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
}
mod page {
    use super::{Kagan, renamed_from};
    use crate::design::{ROW_TWO_LINE, SpaceScale as _, SpaceStep, space};
    use crate::kagan::changes::counts::{counts, files_label};
    use crate::kagan::review::model::{Pane, Review};
    use crate::theme::TypeScale as _;
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::prelude::FluentBuilder as _;
    use gpui::{
        AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
        StatefulInteractiveElement as _, Styled as _, Window, div, px,
    };
    use kg_domain::{DiffOp, DiffScope, DiffStatus, Op, OpResult};
    use kg_kit::component::{ActiveTheme as _, h_flex};
    use std::collections::{BTreeMap, BTreeSet};
    impl Kagan {
        fn review_scope_row(
            window: &mut Window,
            review: &Review,
            cx: &mut Context<Self>,
        ) -> AnyElement {
            let kagan = cx.entity();
            let mut group = crate::design::Segmented::new("review-scope", "Diff scope");
            for (scope, label) in [
                (DiffScope::Uncommitted, "Uncommitted"),
                (DiffScope::Branch, "Branch"),
                (DiffScope::Commit, "Last commit"),
            ] {
                let kagan = kagan.clone();
                group = group.segment(crate::design::Segment::new(
                    format!("review-scope-{label}"),
                    label,
                    review.scope == scope,
                    move |_, window, cx| {
                        kagan.update(cx, |this, cx| {
                            if this.set_scope(scope) {
                                this.load_changes(cx);
                            }
                            this.focus_review(window, cx);
                        });
                    },
                ));
            }
            group.render(window, cx)
        }
        pub(super) fn review_summary(
            &self,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> AnyElement {
            let Some(review) = self.screen.review() else {
                return div().into_any_element();
            };
            let (directory, name) = crate::kagan::files::directory_and_name(&review.path);
            let path = if directory.is_empty() {
                name.to_owned()
            } else {
                format!("{directory}/{name}")
            };
            let hint = review.renamed_from.as_ref().map_or_else(
                || path.clone(),
                |old| format!("{path} · renamed from {old}"),
            );
            let files = self.changes.files(review.repo.as_deref());
            let added: u32 = files.iter().map(|file| file.added).sum();
            let removed: u32 = files.iter().map(|file| file.removed).sum();
            let count = files.len();
            let viewed = files
                .iter()
                .filter(|file| self.is_viewed(&file.path, cx))
                .count();
            let muted = cx.theme().muted_foreground;
            let scopes = Self::review_scope_row(window, review, cx);
            h_flex()
                .id("review-head")
                .ui_container()
                .flex_none()
                .h(px(ROW_TWO_LINE))
                .px(px(space(SpaceStep::Md, cx)))
                .gap(px(space(SpaceStep::Md, cx)))
                .items_center()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(gpui::px(space(SpaceStep::Xs, cx)))
                        .type_body(cx)
                        .child(div().flex_none().text_color(muted).child("Changes"))
                        .child(div().flex_none().text_color(muted).child("/"))
                        .child(
                            div()
                                .id("review-title")
                                .ui_observe_as(Facts::button(path))
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(name.to_owned())
                                .tooltip(move |window, cx| {
                                    kg_kit::component::tooltip::Tooltip::new(hint.clone())
                                        .build(window, cx)
                                }),
                        ),
                )
                .when(!self.review_narrow(), |head| {
                    head.child(
                        h_flex()
                            .flex_none()
                            .gap_sm(cx)
                            .type_caption(cx)
                            .text_color(muted)
                            .child(div().flex_none().child(files_label(count)))
                            .child(counts(added, removed, cx))
                            .child(
                                div()
                                    .id("review-viewed-count")
                                    .ui_container()
                                    .aria_label(format!("{viewed} of {count} viewed"))
                                    .child(format!("· {viewed} of {count} viewed")),
                            ),
                    )
                })
                .child(div().flex_none().child(scopes))
                .child(super::actions::tool(
                    "review-close",
                    kg_kit::icons::IconName::X,
                    "Close",
                    &review.focus,
                    super::CloseReview,
                    cx,
                ))
                .into_any_element()
        }
        fn viewed_key(&self, path: &str, cx: &Context<Self>) -> Option<String> {
            let project = self.shown_project(cx)?;
            let review = self.screen.review()?;
            let scope = review.scope;
            Some(match &review.repo {
                Some(repo) => format!("{project}:{scope:?}:{repo}:{path}"),
                None => format!("{project}:{scope:?}:{path}"),
            })
        }
        pub(super) fn is_viewed(&self, path: &str, cx: &Context<Self>) -> bool {
            self.viewed_key(path, cx)
                .is_some_and(|key| self.changes.viewed.contains_key(&key))
        }
        pub(super) fn invalidate_viewed(&mut self, cx: &mut Context<Self>) {
            let Some(review) = self.screen.review() else {
                return;
            };
            let Some(key) = self.viewed_key(&review.path, cx) else {
                return;
            };
            if self
                .changes
                .viewed
                .get(&key)
                .is_some_and(|mark| mark != &review.revision)
            {
                self.changes.viewed.remove(&key);
                crate::kagan::layout::save(
                    kg_domain::prefs::REVIEW_VIEWED,
                    &self.changes.viewed,
                    cx,
                );
            }
        }
        fn section_stats(&self) -> BTreeMap<String, (DiffStatus, u32, u32)> {
            self.changes
                .sections
                .iter()
                .flat_map(|section| {
                    let repo = (!self.changes.single).then_some(section.name.as_str());
                    section.files.iter().map(move |file| {
                        (
                            crate::kagan::changes::file_key(repo, &file.path),
                            (file.status, file.added, file.removed),
                        )
                    })
                })
                .collect()
        }
        pub(in crate::kagan) fn validate_viewed(&mut self, cx: &mut Context<Self>) {
            if self.changes.viewed_checking != Some(false) {
                return;
            }
            let Some(review) = self.screen.review() else {
                return;
            };
            let current = self.section_stats();
            let changed = changed_keys(&self.changes.viewed_snapshot, &current);
            let thread = review.thread.clone();
            let scope = review.scope;
            let worktree = review.worktree.clone();
            let repo = review.repo.as_deref();
            let paths: Vec<String> = self
                .changes
                .files(repo)
                .iter()
                .filter(|file| changed.contains(&crate::kagan::changes::file_key(repo, &file.path)))
                .map(|file| file.path.clone())
                .collect();
            let checks: Vec<_> = paths
                .into_iter()
                .filter_map(|path| {
                    let key = self.viewed_key(&path, cx)?;
                    let mark = self.changes.viewed.get(&key)?.clone();
                    let op = Op::Diff(DiffOp::Show {
                        query: crate::kagan::changes::query(
                            thread.clone(),
                            scope,
                            worktree.clone().into_iter().collect(),
                            self.changes.base.clone(),
                            self.changes.rev.clone(),
                        ),
                        path,
                    });
                    let task = crate::kagan::dispatch::send(op, cx);
                    Some((key, mark, task))
                })
                .collect();
            record_viewed(&mut self.changes.viewed_snapshot, repo, current);
            if checks.is_empty() {
                return;
            }
            self.changes.viewed_checking = Some(true);
            self.changes.viewed_check = cx.spawn(async move |this, cx| {
                let mut changed = Vec::new();
                for (key, mark, task) in checks {
                    if let Ok(OpResult::DiffFile(view)) = task.await
                        && view.revision != mark
                    {
                        changed.push((key, mark));
                    }
                }
                _ = this.update(cx, |this, cx| {
                    this.changes.viewed_checking = Some(false);
                    let mut dirty = false;
                    for (key, mark) in changed {
                        if this.changes.viewed.get(&key) == Some(&mark) {
                            this.changes.viewed.remove(&key);
                            dirty = true;
                        }
                    }
                    if dirty {
                        crate::kagan::layout::save(
                            kg_domain::prefs::REVIEW_VIEWED,
                            &this.changes.viewed,
                            cx,
                        );
                        cx.notify();
                    }
                    this.validate_viewed(cx);
                });
            });
        }
        pub(super) fn toggle_viewed(&mut self, cx: &mut Context<Self>) {
            if self.changes.viewed_checking.is_none() {
                return;
            }
            let Some(review) = self.screen.review() else {
                return;
            };
            let Some(key) = self.viewed_key(&review.path, cx) else {
                return;
            };
            if self.changes.viewed.remove(&key).is_none() {
                self.changes.viewed.insert(key, review.revision.clone());
            }
            crate::kagan::layout::save(kg_domain::prefs::REVIEW_VIEWED, &self.changes.viewed, cx);
            cx.notify();
        }
        pub(super) fn review_file(&mut self, next: bool, cx: &mut Context<Self>) {
            let files = self.review_files(true, cx);
            let all = self.review_files(false, cx);
            let Some(index) = self
                .screen
                .review()
                .and_then(|review| all.iter().position(|path| *path == review.path))
            else {
                return;
            };
            let candidates: Box<dyn Iterator<Item = &String>> = if next {
                Box::new(all.iter().skip(index + 1))
            } else {
                Box::new(all[..index].iter().rev())
            };
            let Some(path) = candidates.into_iter().find(|path| files.contains(path)) else {
                return;
            };
            let path = path.clone();
            self.select_review_file(&path, cx);
        }
        pub(super) fn select_review_file(&mut self, path: &str, cx: &mut Context<Self>) {
            let Some(review) = self.screen.review() else {
                return;
            };
            let repo = review.repo.clone();
            let Some(file) = self
                .changes
                .files(repo.as_deref())
                .iter()
                .find(|file| file.path == path)
                .cloned()
            else {
                return;
            };
            let Some(review) = self.screen.review_mut() else {
                return;
            };
            if review.path == file.path {
                review.pane = Pane::File;
                cx.notify();
                return;
            }
            let draft = self
                .review_drafts
                .active(&review.thread, review.scope, &file.path);
            review.pane = Pane::File;
            review.retarget(review.scope, file.path.clone(), renamed_from(&file), draft);
            self.changes.selected =
                Some(crate::kagan::changes::file_key(repo.as_deref(), &file.path));
            self.refresh_review(cx);
            cx.notify();
        }
    }
    pub(super) fn record_viewed(
        snapshot: &mut BTreeMap<String, (DiffStatus, u32, u32)>,
        repo: Option<&str>,
        current: BTreeMap<String, (DiffStatus, u32, u32)>,
    ) {
        match repo {
            Some(repo) => {
                let prefix = format!("{repo}/");
                snapshot.retain(|key, _| !key.starts_with(&prefix));
                snapshot.extend(
                    current
                        .into_iter()
                        .filter(|(key, _)| key.starts_with(&prefix)),
                );
            }
            None => *snapshot = current,
        }
    }
    pub(super) fn changed_keys(
        previous: &BTreeMap<String, (DiffStatus, u32, u32)>,
        current: &BTreeMap<String, (DiffStatus, u32, u32)>,
    ) -> BTreeSet<String> {
        current
            .iter()
            .filter(|(key, stats)| previous.get(*key) != Some(*stats))
            .map(|(key, _)| key.clone())
            .collect()
    }
}
mod rows {
    use kg_domain::{DiffFileView, DiffHunk, DiffLine, DiffLineKind};
    use std::ops::Range;
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(in crate::kagan) enum ReviewRow {
        Line {
            line: DiffLine,
            changed: Option<Range<usize>>,
        },
        Fold {
            lines: Vec<DiffLine>,
        },
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum SplitRow {
        Fold(usize),
        Pair {
            old: Option<usize>,
            new: Option<usize>,
        },
    }
    #[must_use]
    pub(super) fn split_rows(rows: &[ReviewRow]) -> Vec<SplitRow> {
        let mut out = Vec::new();
        let mut at = 0;
        while at < rows.len() {
            match &rows[at] {
                ReviewRow::Fold { .. } => {
                    out.push(SplitRow::Fold(at));
                    at += 1;
                }
                ReviewRow::Line { line, .. } if line.kind == DiffLineKind::Remove => {
                    let removed = at;
                    while at < rows.len() && kind_is(rows, at, DiffLineKind::Remove) {
                        at += 1;
                    }
                    let added = at;
                    while at < rows.len() && kind_is(rows, at, DiffLineKind::Add) {
                        at += 1;
                    }
                    let count = (removed..added).count().max((added..at).count());
                    for offset in 0..count {
                        out.push(SplitRow::Pair {
                            old: (removed + offset < added).then_some(removed + offset),
                            new: (added + offset < at).then_some(added + offset),
                        });
                    }
                }
                ReviewRow::Line { line, .. } if line.kind == DiffLineKind::Add => {
                    out.push(SplitRow::Pair {
                        old: None,
                        new: Some(at),
                    });
                    at += 1;
                }
                ReviewRow::Line { .. } => {
                    out.push(SplitRow::Pair {
                        old: Some(at),
                        new: Some(at),
                    });
                    at += 1;
                }
            }
        }
        out
    }
    fn kind_is(rows: &[ReviewRow], at: usize, kind: DiffLineKind) -> bool {
        matches!(rows.get(at), Some(ReviewRow::Line { line, .. }) if line.kind == kind)
    }
    #[must_use]
    pub(super) fn review_rows(view: &DiffFileView) -> Vec<ReviewRow> {
        let file: Vec<&str> = view.file.as_deref().unwrap_or("").lines().collect();
        let mut rows = Vec::new();
        let mut next_new = 1u32;
        let mut next_old = 1u32;
        for hunk in &view.hunks {
            let count = hunk.new_start.saturating_sub(next_new) as usize;
            let start = next_new.saturating_sub(1) as usize;
            let end = start.saturating_add(count).min(file.len());
            if start < end {
                rows.push(fold(&file, start, end, next_old, next_new));
            }
            next_old = hunk.old_start.max(1);
            next_new = hunk.new_start.max(1);
            let mut index = 0;
            while index < hunk.lines.len() {
                let start = index;
                while index < hunk.lines.len() && hunk.lines[index].kind == DiffLineKind::Remove {
                    index += 1;
                }
                let middle = index;
                while index < hunk.lines.len() && hunk.lines[index].kind == DiffLineKind::Add {
                    index += 1;
                }
                if start == index {
                    rows.push(ReviewRow::Line {
                        line: hunk.lines[index].clone(),
                        changed: None,
                    });
                    index += 1;
                } else {
                    let (removed, added) = (&hunk.lines[start..middle], &hunk.lines[middle..index]);
                    rows.extend(replaced_rows(removed, added));
                }
            }
            for line in &hunk.lines {
                if let Some(old) = line.old {
                    next_old = old.saturating_add(1);
                }
                if let Some(new) = line.new {
                    next_new = new.saturating_add(1);
                }
            }
        }
        let start = next_new.saturating_sub(1) as usize;
        if start < file.len() {
            rows.push(fold(&file, start, file.len(), next_old, next_new));
        }
        rows
    }
    fn replaced_rows<'a>(
        removed: &'a [DiffLine],
        added: &'a [DiffLine],
    ) -> impl Iterator<Item = ReviewRow> + 'a {
        let changes: Vec<_> = removed
            .iter()
            .zip(added)
            .map(|(old, new)| similar_change(&old.text, &new.text).unzip())
            .collect();
        let (old, new): (Vec<_>, Vec<_>) = changes.into_iter().unzip();
        let side = |lines: &'a [DiffLine], changes: Vec<Option<Range<usize>>>| {
            lines
                .iter()
                .zip(changes.into_iter().chain(std::iter::repeat(None)))
                .map(|(line, changed)| ReviewRow::Line {
                    line: line.clone(),
                    changed,
                })
        };
        side(removed, old).chain(side(added, new))
    }
    fn fold(file: &[&str], start: usize, end: usize, next_old: u32, next_new: u32) -> ReviewRow {
        let lines = file[start..end]
            .iter()
            .enumerate()
            .map(|(offset, text)| {
                let offset = u32::try_from(offset).unwrap_or(u32::MAX);
                DiffLine {
                    kind: DiffLineKind::Context,
                    old: Some(next_old.saturating_add(offset)),
                    new: Some(next_new.saturating_add(offset)),
                    text: (*text).to_owned(),
                }
            })
            .collect();
        ReviewRow::Fold { lines }
    }
    fn similar_change(old: &str, new: &str) -> Option<(Range<usize>, Range<usize>)> {
        let (old_range, new_range) = word_change(old, new);
        let kept = old[..old_range.start].chars().count() + old[old_range.end..].chars().count();
        (kept * 2 >= old.chars().count().max(new.chars().count())).then_some((old_range, new_range))
    }
    fn word_change(old: &str, new: &str) -> (Range<usize>, Range<usize>) {
        let mut prefix = 0;
        for (a, b) in old.chars().zip(new.chars()) {
            if a != b {
                break;
            }
            prefix += a.len_utf8();
        }
        while prefix > 0
            && old[prefix..].chars().next().is_some_and(is_word)
            && new[prefix..].chars().next().is_some_and(is_word)
            && old[..prefix].chars().next_back().is_some_and(is_word)
        {
            prefix -= old[..prefix].chars().next_back().map_or(0, char::len_utf8);
        }
        let mut suffix = 0;
        for (a, b) in old[prefix..].chars().rev().zip(new[prefix..].chars().rev()) {
            if a != b {
                break;
            }
            suffix += a.len_utf8();
        }
        while suffix > 0
            && old[..old.len() - suffix]
                .chars()
                .next_back()
                .is_some_and(is_word)
            && new[..new.len() - suffix]
                .chars()
                .next_back()
                .is_some_and(is_word)
            && old[old.len() - suffix..]
                .chars()
                .next()
                .is_some_and(is_word)
        {
            suffix -= old[old.len() - suffix..]
                .chars()
                .next()
                .map_or(0, char::len_utf8);
        }
        (prefix..old.len() - suffix, prefix..new.len() - suffix)
    }
    fn is_word(c: char) -> bool {
        c.is_alphanumeric() || c == '_'
    }
    pub(super) fn widest_row(rows: &[ReviewRow]) -> Option<usize> {
        rows.iter()
            .enumerate()
            .max_by_key(|(_, row)| match row {
                ReviewRow::Line { line, .. } => crate::theme::mono_columns(&line.text),
                ReviewRow::Fold { lines } => format!("{} unmodified lines", lines.len()).len(),
            })
            .map(|(index, _)| index)
    }
    pub(super) fn hunk_rows(rows: &[ReviewRow], hunks: &[DiffHunk]) -> Vec<u32> {
        let firsts: Vec<&DiffLine> = hunks.iter().filter_map(|hunk| hunk.lines.first()).collect();
        let mut at = 0;
        let mut out = Vec::new();
        for (index, row) in rows.iter().enumerate() {
            let ReviewRow::Line { line, .. } = row else {
                continue;
            };
            if at < firsts.len() && line == firsts[at] {
                if let Ok(index) = u32::try_from(index) {
                    out.push(index);
                }
                at += 1;
                if at == firsts.len() {
                    break;
                }
            }
        }
        out
    }
}
mod search {
    use super::Kagan;
    use super::rows::ReviewRow;
    use gpui::{Context, Focusable as _, Window};
    impl Kagan {
        pub(super) fn find_in_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            if let Some(review) = self.screen.review_mut() {
                review.searching = Some(());
                window.focus(&review.search.focus_handle(cx), cx);
                cx.notify();
            }
        }
        pub(super) fn search_match(&mut self, next: bool, cx: &mut Context<Self>) {
            let side_by_side = self.review_side_by_side(cx);
            let virtual_rows = self.review_virtual_rows(cx);
            let Some(review) = self.screen.review_mut() else {
                return;
            };
            let query = review.search.read(cx).value().to_lowercase();
            if query.is_empty() {
                return;
            }
            let matches: Vec<_> = review
                .rows
                .iter()
                .enumerate()
                .filter_map(|(index, row)| {
                    let found = match row {
                        ReviewRow::Line { line, .. } => line.text.to_lowercase().contains(&query),
                        ReviewRow::Fold { lines } => lines
                            .iter()
                            .any(|line| line.text.to_lowercase().contains(&query)),
                    };
                    found.then_some(index)
                })
                .collect();
            if matches.is_empty() {
                review.match_at = None;
                cx.notify();
                return;
            }
            let at = review.match_at.map_or(0, |at| {
                if next {
                    (at + 1) % matches.len()
                } else {
                    (at + matches.len() - 1) % matches.len()
                }
            });
            let row = matches[at];
            review.match_at = Some(at);
            review.match_row = Some(row);
            let mut expands = false;
            if let Some(ReviewRow::Fold { lines }) = review.rows.get(row)
                && let Some(line) = lines.first().and_then(|line| line.new.or(line.old))
            {
                review.expanded.insert(line);
                expands = true;
            }
            let row = if side_by_side {
                super::split::split_row_in(&review.split, row).unwrap_or(row)
            } else {
                row
            };
            review.scroll_to(row, virtual_rows && !expands, true);
            cx.notify();
        }
    }
}
mod split {
    use super::lines::{gutter, line_fade, line_has_key, line_width, row_height};
    use super::rows::{ReviewRow, SplitRow};
    use crate::design::geometry::review;
    use crate::kagan::Kagan;
    use gpui::{
        AnyElement, App, Context, IntoElement, ParentElement as _, Pixels, Styled as _, div, px,
    };
    use kg_domain::{DiffLine, DiffSide};
    use kg_kit::component::{ActiveTheme as _, h_flex, v_flex};
    use std::ops::Range;
    const MIN_COLUMNS: usize = 40;
    #[derive(Clone, Copy)]
    struct SideLine<'a> {
        side: DiffSide,
        number: u32,
        line: &'a DiffLine,
        changed: Option<&'a Range<usize>>,
    }
    impl Kagan {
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
            let centre = f32::from(self.viewport) - crate::kagan::layout::RAIL_WIDTH - left - right;
            let tree = !self.review_narrow()
                && self.screen.review().is_some_and(|review| review.tree_shown);
            centre - if tree { review::TREE_WIDTH } else { 0. }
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
            if let Some(key) = self.collapsed_fold(lines) {
                Self::review_fold_closed(key, lines, false, cx)
            } else {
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
        fn split_fold_line(
            &self,
            line: &DiffLine,
            index: usize,
            column: Pixels,
            cx: &mut Context<Self>,
        ) -> AnyElement {
            let marked = self.screen.review().is_some_and(|review| {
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
                return div().flex_1().min_w_0().h(row_height()).into_any_element();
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
                .child(self.comments_under(line.side, line.number, cx))
                .child(self.annotations_under(line.side, line.number, cx))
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
            rows.get(at).is_some_and(|row| {
                matches!(row, ReviewRow::Line { line, .. } if line_has_key(line, cursor.0, cursor.1))
            })
        })
        }
        fn cursor_on(&self, line: &DiffLine) -> bool {
            self.screen.review().is_some_and(|review| {
                review
                    .cursor
                    .is_some_and(|(side, number)| line_has_key(line, side, number))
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
    pub(super) fn split_row_in(split: &[SplitRow], canonical: usize) -> Option<usize> {
        split.iter().position(|row| match row {
            SplitRow::Fold(at) => *at == canonical,
            SplitRow::Pair { old, new } => *old == Some(canonical) || *new == Some(canonical),
        })
    }
    pub(super) fn side_by_side_room(cx: &App) -> f32 {
        2. * (crate::theme::mono_width(MIN_COLUMNS, cx) + f32::from(gutter()) + review::SPLIT_INSET)
    }
}
#[cfg(test)]
pub(crate) mod tests;
mod text {
    use kg_domain::{DiffFile, DiffFileView, DiffLineKind, DiffStatus};
    pub(super) fn layout(view: &DiffFileView) -> (String, Vec<u32>) {
        let mut rows: Vec<String> = Vec::new();
        let mut starts: Vec<u32> = Vec::new();
        for hunk in &view.hunks {
            starts.push(u32::try_from(rows.len()).unwrap_or(u32::MAX));
            let old = hunk
                .lines
                .iter()
                .filter(|line| line.kind != DiffLineKind::Add)
                .count();
            let new = hunk
                .lines
                .iter()
                .filter(|line| line.kind != DiffLineKind::Remove)
                .count();
            rows.push(format!(
                "@@ -{},{old} +{},{new} @@",
                hunk.old_start, hunk.new_start
            ));
            for line in &hunk.lines {
                rows.push(format!(
                    "{} {} {} {}",
                    sign(line.kind),
                    number(line.old),
                    number(line.new),
                    line.text
                ));
            }
        }
        (rows.join("\n"), starts)
    }
    pub(super) fn sign(kind: DiffLineKind) -> char {
        match kind {
            DiffLineKind::Add => '+',
            DiffLineKind::Remove => '-',
            DiffLineKind::Context => ' ',
        }
    }
    pub(super) fn number(line: Option<u32>) -> String {
        line.map_or_else(|| " ".repeat(5), |line| format!("{line:>5}"))
    }
    pub(super) fn renamed_from(file: &DiffFile) -> Option<String> {
        (file.status == DiffStatus::Renamed)
            .then(|| file.old_path.clone())
            .flatten()
    }
    pub(super) fn notice(view: &DiffFileView) -> Option<String> {
        if view.binary {
            Some("This file is binary. Its text is not shown.".to_owned())
        } else if view.too_large {
            Some("This file is too large to show.".to_owned())
        } else if view.truncated {
            Some("This diff is too large to show.".to_owned())
        } else if view.hunks.is_empty() {
            Some("No line changes.".to_owned())
        } else {
            None
        }
    }
}
pub(super) mod tree {
    use super::Kagan;
    use crate::kagan::review::model::Review;
    use gpui::{Context, FocusHandle, Window, actions};
    use kg_domain::DiffFile;
    use std::collections::BTreeMap;
    actions!(review_tree, [Up, Down, Left, Right, Home, End, Open]);
    pub(in crate::kagan) const CONTEXT: &str = "ReviewTree";
    #[derive(Default)]
    struct Folder<'a> {
        folders: BTreeMap<&'a str, Folder<'a>>,
        files: Vec<&'a DiffFile>,
        count: usize,
    }
    #[derive(Clone, Copy)]
    enum TreeKey {
        Up,
        Down,
        Left,
        Right,
        Home,
        End,
        Open,
    }
    #[derive(Clone)]
    struct TreeRow {
        path: String,
        folder: bool,
        focus: FocusHandle,
        tab: bool,
    }
    fn ordered_files(
        folder: &Folder<'_>,
        parent: &str,
        collapsed: &std::collections::BTreeSet<String>,
        out: &mut Vec<(String, bool)>,
    ) {
        for (name, child) in &folder.folders {
            let (_, path, child) = compact_folder(name, child, parent);
            out.push((path.clone(), true));
            if !collapsed.contains(&path) {
                ordered_files(child, &path, collapsed, out);
            }
        }
        out.extend(folder.files.iter().map(|file| (file.path.clone(), false)));
    }
    fn folder_tree<'a>(files: &[&'a DiffFile]) -> Folder<'a> {
        let mut root = Folder::default();
        for file in files {
            let mut folder = &mut root;
            folder.count += 1;
            let parts: Vec<_> = file.path.split('/').collect();
            for part in &parts[..parts.len().saturating_sub(1)] {
                folder = folder.folders.entry(part).or_default();
                folder.count += 1;
            }
            folder.files.push(file);
        }
        root
    }
    fn compact_folder<'a>(
        name: &str,
        child: &'a Folder<'a>,
        parent: &str,
    ) -> (String, String, &'a Folder<'a>) {
        let mut name = name.to_owned();
        let mut path = if parent.is_empty() {
            name.clone()
        } else {
            format!("{parent}/{name}")
        };
        let mut child = child;
        while child.files.is_empty() && child.folders.len() == 1 {
            let Some((next, nested)) = child.folders.first_key_value() else {
                break;
            };
            name.push('/');
            name.push_str(next);
            path.push('/');
            path.push_str(next);
            child = nested;
        }
        (name, path, child)
    }
    fn tree_order(
        root: &Folder<'_>,
        files: &[&DiffFile],
        review: &Review,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> std::rc::Rc<Vec<TreeRow>> {
        let mut paths = Vec::new();
        if review.tree {
            ordered_files(root, "", &review.collapsed, &mut paths);
        } else {
            paths.extend(files.iter().map(|file| (file.path.clone(), false)));
        }
        let active = review
            .tree_focus
            .as_ref()
            .filter(|path| paths.iter().any(|(candidate, _)| candidate == *path))
            .or_else(|| {
                paths
                    .iter()
                    .find(|(path, _)| *path == review.path)
                    .map(|(path, _)| path)
            })
            .or_else(|| paths.first().map(|(path, _)| path))
            .cloned();
        let order: std::rc::Rc<Vec<TreeRow>> = std::rc::Rc::new(
            paths
                .into_iter()
                .map(|(path, folder)| {
                    let focus =
                        crate::design::tab_stop(window, cx, format!("review-tree-focus-{path}"));
                    TreeRow {
                        tab: active.as_ref() == Some(&path),
                        path,
                        folder,
                        focus,
                    }
                })
                .collect(),
        );
        order
    }
    mod view {
        use super::{
            CONTEXT, Down, End, Folder, Home, Left, Open, Right, TreeKey, TreeRow, Up,
            compact_folder, folder_tree, ordered_files, tree_order,
        };
        use crate::design::{
            ROW_ONE_LINE, SpaceScale as _, SpaceStep, fixed, geometry::review, space,
        };
        use crate::kagan::Kagan;
        use crate::kagan::actions::NAV_CONTEXT;
        use crate::kagan::changes::counts;
        use crate::theme::{self, TypeScale as _};
        use crate::ui_observe::UiObserveExt as _;
        use crate::ui_registry::Facts;
        use gpui::prelude::FluentBuilder as _;
        use gpui::{
            Action, AnyElement, App, Context, ElementId, Focusable as _, InteractiveElement as _,
            IntoElement, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window,
            div,
        };
        use kg_domain::{DiffFile, DiffStatus};
        use kg_kit::component::input::Input;
        use kg_kit::component::scroll::ScrollableElement as _;
        use kg_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
        use kg_kit::icons::IconName;
        use std::collections::BTreeMap;
        macro_rules! tree_row {
            ($row:expr, $focus:expr, $path:expr, $selected:expr, $tab:expr, $focused:expr, $cx:expr) => {
                $row.ui_observe_as(Facts {
                    focus: Some($focus.clone()),
                    selected: $selected,
                    ..Facts::button($path.clone())
                })
                .track_focus(&$focus)
                .tab_stop($tab)
                .border_1()
                .border_color(gpui::transparent_black())
                .when($focused, |row| row.border_color($cx.theme().ring))
            };
        }
        impl Kagan {
            fn tree_key(
                &mut self,
                path: &str,
                rows: &[TreeRow],
                key: TreeKey,
                window: &mut Window,
                cx: &mut Context<Self>,
            ) {
                let Some(index) = rows.iter().position(|row| row.path == path) else {
                    return;
                };
                let row = &rows[index];
                let target = match key {
                    TreeKey::Up => Some(index.saturating_sub(1)),
                    TreeKey::Down => Some((index + 1).min(rows.len() - 1)),
                    TreeKey::Home => Some(0),
                    TreeKey::End => Some(rows.len() - 1),
                    TreeKey::Left
                        if row.folder
                            && self
                                .screen
                                .review()
                                .is_some_and(|review| !review.collapsed.contains(path)) =>
                    {
                        if let Some(review) = self.screen.review_mut() {
                            review.collapsed.insert(path.to_owned());
                        }
                        cx.notify();
                        None
                    }
                    TreeKey::Left => rows[..index].iter().rposition(|candidate| {
                        candidate.folder
                            && path
                                .strip_prefix(&candidate.path)
                                .is_some_and(|suffix| suffix.starts_with('/'))
                    }),
                    TreeKey::Right
                        if row.folder
                            && self
                                .screen
                                .review()
                                .is_some_and(|review| review.collapsed.contains(path)) =>
                    {
                        if let Some(review) = self.screen.review_mut() {
                            review.collapsed.remove(path);
                        }
                        cx.notify();
                        None
                    }
                    TreeKey::Right if row.folder && index + 1 < rows.len() => Some(index + 1),
                    TreeKey::Open if row.folder => {
                        if let Some(review) = self.screen.review_mut()
                            && !review.collapsed.remove(path)
                        {
                            review.collapsed.insert(path.to_owned());
                        }
                        cx.notify();
                        None
                    }
                    TreeKey::Open => {
                        self.select_review_file(path, cx);
                        None
                    }
                    TreeKey::Right => None,
                };
                if let Some(target) = target {
                    if let Some(review) = self.screen.review_mut() {
                        review.tree_focus = Some(rows[target].path.clone());
                    }
                    window.focus(&rows[target].focus, cx);
                    cx.notify();
                }
            }
            pub(in crate::kagan) fn review_files(
                &self,
                visible: bool,
                cx: &Context<Self>,
            ) -> Vec<String> {
                let Some(review) = self.screen.review() else {
                    return Vec::new();
                };
                let query = review.filter.read(cx).value().to_lowercase();
                let files: Vec<_> = self
                    .changes
                    .files(review.repo.as_deref())
                    .iter()
                    .filter(|file| !visible || file.path.to_lowercase().contains(&query))
                    .collect();
                if !review.tree {
                    return files.iter().map(|file| file.path.clone()).collect();
                }
                let root = folder_tree(&files);
                let mut order = Vec::new();
                let expanded = std::collections::BTreeSet::new();
                ordered_files(
                    &root,
                    "",
                    if visible {
                        &review.collapsed
                    } else {
                        &expanded
                    },
                    &mut order,
                );
                order
                    .into_iter()
                    .filter_map(|(path, folder)| (!folder).then_some(path))
                    .collect()
            }
            pub(in crate::kagan) fn review_tree(
                &self,
                narrow: bool,
                window: &mut Window,
                cx: &mut Context<Self>,
            ) -> AnyElement {
                let Some(review) = self.screen.review() else {
                    return div().into_any_element();
                };
                let focus = review.filter.focus_handle(cx);
                let query = review.filter.read(cx).value().to_lowercase();
                let files: Vec<&DiffFile> = self
                    .changes
                    .files(review.repo.as_deref())
                    .iter()
                    .filter(|file| file.path.to_lowercase().contains(&query))
                    .collect();
                let root = folder_tree(&files);
                let order = tree_order(&root, &files, review, window, cx);
                let lookup: BTreeMap<_, _> =
                    order.iter().map(|row| (row.path.clone(), row)).collect();
                let rows = if review.tree {
                    self.tree_rows(&root, "", 0, &lookup, window, cx)
                } else {
                    files
                        .iter()
                        .map(|file| self.tree_file(file, &file.path, 0, &lookup, window, cx))
                        .collect()
                };
                v_flex()
                    .h_full()
                    .w(gpui::px(review::TREE_WIDTH))
                    .flex_shrink_0()
                    .min_h_0()
                    .border_l_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .id("review-tree-bar")
                            .ui_container()
                            .h(gpui::px(fixed::BAR_HEIGHT))
                            .flex_none()
                            .px_sm(cx)
                            .gap_sm(cx)
                            .items_center()
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .when(narrow, |bar| {
                                bar.child(Self::review_pane_toggle(review, cx))
                            })
                            .child(
                                div()
                                    .id("review-filter")
                                    .flex_1()
                                    .min_w_0()
                                    .ui_observe_as(Facts::input("Filter files", &review.filter, cx))
                                    .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                                        window.focus(&focus, cx);
                                    })
                                    .child(
                                        Input::new(&review.filter)
                                            .text_size(gpui::px(crate::theme::type_body(cx)))
                                            .small(),
                                    ),
                            )
                            .child({
                                let kagan = cx.entity();
                                let mut group =
                                    crate::design::Segmented::new("review-tree-mode", "File list");
                                for target in [true, false] {
                                    let label = if target { "Tree" } else { "Path" };
                                    let id = if target { "review-tree" } else { "review-path" };
                                    let icon = if target {
                                        kg_kit::icons::IconName::ListTree
                                    } else {
                                        kg_kit::icons::IconName::List
                                    };
                                    let kagan = kagan.clone();
                                    group = group.segment(
                                        crate::design::Segment::new(
                                            id,
                                            label,
                                            review.tree == target,
                                            move |_, window, cx| {
                                                kagan.update(cx, |this, cx| {
                                                    if let Some(review) = this.screen.review_mut() {
                                                        review.tree = target;
                                                    }
                                                    this.focus_review(window, cx);
                                                    cx.notify();
                                                });
                                            },
                                        )
                                        .icon(icon),
                                    );
                                }
                                div().flex_none().child(group.render(window, cx))
                            }),
                    )
                    .child(Self::tree_list(rows, &order, &query, files.is_empty(), cx))
                    .into_any_element()
            }
            fn tree_list(
                rows: Vec<AnyElement>,
                order: &std::rc::Rc<Vec<TreeRow>>,
                query: &str,
                empty: bool,
                cx: &mut Context<Self>,
            ) -> AnyElement {
                div()
                    .key_context(NAV_CONTEXT)
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .key_context(CONTEXT)
                            .flex_1()
                            .min_h_0()
                            .px_sm(cx)
                            .py(gpui::px(space(SpaceStep::Xs, cx)))
                            .ui_container()
                            .overflow_y_scrollbar()
                            .id("review-tree-list")
                            .on_action(Self::on_tree::<Up>(order, TreeKey::Up, cx))
                            .on_action(Self::on_tree::<Down>(order, TreeKey::Down, cx))
                            .on_action(Self::on_tree::<Left>(order, TreeKey::Left, cx))
                            .on_action(Self::on_tree::<Right>(order, TreeKey::Right, cx))
                            .on_action(Self::on_tree::<Home>(order, TreeKey::Home, cx))
                            .on_action(Self::on_tree::<End>(order, TreeKey::End, cx))
                            .on_action(Self::on_tree::<Open>(order, TreeKey::Open, cx))
                            .children(rows)
                            .when(empty, |list| {
                                list.child(
                                    div()
                                        .p(gpui::px(space(SpaceStep::Sm, cx)))
                                        .type_body(cx)
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!("No files match “{query}”.")),
                                )
                            }),
                    )
                    .into_any_element()
            }
            fn on_tree<A: Action>(
                order: &std::rc::Rc<Vec<TreeRow>>,
                key: TreeKey,
                cx: &Context<Self>,
            ) -> impl Fn(&A, &mut Window, &mut App) + 'static {
                let order = order.clone();
                cx.listener(move |this, _: &A, window, cx| {
                    if let Some(row) = order.iter().find(|row| row.focus.is_focused(window)) {
                        this.tree_key(&row.path, &order, key, window, cx);
                    }
                })
            }
            fn tree_rows(
                &self,
                folder: &Folder<'_>,
                parent: &str,
                depth: u16,
                lookup: &BTreeMap<String, &TreeRow>,
                window: &mut Window,
                cx: &mut Context<Self>,
            ) -> Vec<AnyElement> {
                let mut rows = Vec::new();
                for (name, child) in &folder.folders {
                    let (name, path, child) = compact_folder(name, child, parent);
                    let collapsed = self
                        .screen
                        .review()
                        .is_some_and(|review| review.collapsed.contains(&path));
                    let key = path.clone();
                    let Some(item) = lookup.get(&path) else {
                        continue;
                    };
                    let focus = item.focus.clone();
                    let focused = focus.is_focused(window);
                    let click_focus = focus.clone();
                    rows.push(
                        tree_row!(
                            h_flex().id(ElementId::Name(format!("review-folder-{path}").into())),
                            focus,
                            path,
                            None,
                            item.tab,
                            focused,
                            cx
                        )
                        .pl(gpui::px(
                            f32::from(depth) * review::TREE_DEPTH_STEP + review::TREE_FOLDER_INSET,
                        ))
                        .pr(gpui::px(space(SpaceStep::Sm, cx)))
                        .h(gpui::px(ROW_ONE_LINE))
                        .gap(gpui::px(space(SpaceStep::Xs, cx)))
                        .rounded(cx.theme().radius)
                        .type_body(cx)
                        .hover(|row| row.bg(cx.theme().list_hover))
                        .child(
                            Icon::new(if collapsed {
                                IconName::ChevronRight
                            } else {
                                IconName::ChevronDown
                            })
                            .xsmall()
                            .text_color(cx.theme().muted_foreground),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_ellipsis()
                                .text_color(cx.theme().muted_foreground)
                                .child(name),
                        )
                        .child(
                            div()
                                .text_color(cx.theme().muted_foreground)
                                .child(child.count.to_string()),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(review) = this.screen.review_mut()
                                && !review.collapsed.remove(&key)
                            {
                                review.collapsed.insert(key.clone());
                            }
                            if let Some(review) = this.screen.review_mut() {
                                review.tree_focus = Some(key.clone());
                            }
                            window.focus(&click_focus, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                    );
                    if !collapsed {
                        rows.extend(self.tree_rows(child, &path, depth + 1, lookup, window, cx));
                    }
                }
                for file in &folder.files {
                    let name = file.path.rsplit('/').next().unwrap_or(&file.path);
                    rows.push(self.tree_file(file, name, depth, lookup, window, cx));
                }
                rows
            }
            fn file_name(
                file: &DiffFile,
                name: &str,
                viewed: bool,
                selected: bool,
                cx: &App,
            ) -> AnyElement {
                let (folder, base) = crate::kagan::files::directory_and_name(name);
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .when(viewed && !selected, |name| {
                                name.text_color(cx.theme().muted_foreground)
                            })
                            .when(file.status == DiffStatus::Deleted, |name| {
                                name.line_through().text_color(cx.theme().muted_foreground)
                            })
                            .child(base.to_owned()),
                    )
                    .when(!folder.is_empty(), |row| {
                        row.child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("  {folder}")),
                        )
                    })
                    .into_any_element()
            }
            fn tree_file(
                &self,
                file: &DiffFile,
                name: &str,
                depth: u16,
                lookup: &BTreeMap<String, &TreeRow>,
                window: &mut Window,
                cx: &mut Context<Self>,
            ) -> AnyElement {
                let path = file.path.clone();
                let Some(item) = lookup.get(&path) else {
                    return div().into_any_element();
                };
                let focus = item.focus.clone();
                let focused = focus.is_focused(window);
                let click_focus = focus.clone();
                let selected = self.screen.review().map(|review| &review.path) == Some(&path);
                let annotations = self.screen.review().map_or(0, |review| {
                    self.agent_annotations
                        .count(&review.thread, review.scope, &path)
                });
                let kind = counts::kind(file.status);
                let viewed = self.is_viewed(&file.path, cx);
                tree_row!(
                    h_flex().id(ElementId::Name(format!("review-file-{path}").into())),
                    focus,
                    path,
                    Some(selected),
                    item.tab,
                    focused,
                    cx
                )
                .pl(gpui::px(
                    f32::from(depth) * review::TREE_DEPTH_STEP + review::TREE_FILE_INSET,
                ))
                .pr(gpui::px(space(SpaceStep::Sm, cx)))
                .h(gpui::px(ROW_ONE_LINE))
                .gap(gpui::px(space(SpaceStep::Xs, cx)))
                .rounded(cx.theme().radius)
                .type_body(cx)
                .when(selected, |row| row.bg(cx.theme().list_active))
                .hover(|row| row.bg(cx.theme().list_hover))
                .child(
                    div()
                        .w(gpui::px(fixed::KIND_COLUMN))
                        .type_caption(cx)
                        .font_family(cx.theme().mono_font_family.clone())
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(cx.theme().muted_foreground)
                        .child(kind),
                )
                .child(Self::file_name(file, name, viewed, selected, cx))
                .when(viewed, |row| row.child("✓"))
                .when(annotations > 0, |row| {
                    row.child(
                        div()
                            .id(ElementId::Name(
                                format!("review-file-annotations-{path}").into(),
                            ))
                            .ui_observe_as(Facts::label(
                                "Agent annotations",
                                annotations.to_string(),
                            ))
                            .flex_none()
                            .type_caption(cx)
                            .text_color(cx.theme().info)
                            .child(format!("{annotations}")),
                    )
                })
                .when(file.added > 0, |row| {
                    row.child(
                        div()
                            .type_caption(cx)
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_color(theme::added(cx))
                            .child(format!("+{}", file.added)),
                    )
                })
                .when(file.removed > 0, |row| {
                    row.child(
                        div()
                            .type_caption(cx)
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_color(cx.theme().danger)
                            .child(format!("−{}", file.removed)),
                    )
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(review) = this.screen.review_mut() {
                        review.tree_focus = Some(path.clone());
                    }
                    this.select_review_file(&path, cx);
                    window.focus(&click_focus, cx);
                }))
                .into_any_element()
            }
        }
    }
}

pub(super) use crate::kagan::review::model::AgentAnnotations;
pub(super) use crate::kagan::review::model::Drafts;
use crate::kagan::review::model::Review;

use text::renamed_from;

use gpui::actions;
use kg_domain::{DiffScope, ThreadId};

use super::Kagan;

pub(crate) const CONTEXT: &str = "Review";
// A comment's box: deeper than the patch, so its own typing and arrows keep their keys.
pub(crate) const DRAFT: &str = "CommentDraft";

actions!(
    review,
    [
        CloseReview,
        NextChange,
        PrevChange,
        FindInDiff,
        NextMatch,
        PrevMatch,
        NextFile,
        PrevFile,
        ToggleViewed,
        ToggleWrap,
        ToggleSplit,
        SendReview,
        NextLine,
        PrevLine,
        ExtendNextLine,
        ExtendPrevLine,
        AddComment
    ]
);

struct ReadExpect {
    generation: u64,
    thread: ThreadId,
    scope: DiffScope,
    path: String,
    worktree: Option<std::path::PathBuf>,
}

impl Review {
    pub(super) fn retarget(
        &mut self,
        scope: DiffScope,
        path: String,
        renamed_from: Option<String>,
        draft: Option<usize>,
    ) {
        self.scope = scope;
        self.path = path;
        self.renamed_from = renamed_from;
        self.draft = draft;
        self.shown.clear();
        self.rows.clear();
        self.split.clear();
        self.cursor = None;
        self.anchor = None;
        self.pending_scroll = None;
        self.expanded.clear();
        self.loading = false;
        self.generation = self.generation.wrapping_add(1);
    }
}

pub(super) mod model {
    use crate::kagan::{
        ThreadKey,
        review::rows::{ReviewRow, SplitRow},
    };
    use gpui::{
        AnyWindowHandle, Entity, FocusHandle, ScrollHandle, ScrollStrategy, Subscription, Task,
        UniformListScrollHandle, UniformListScrollState,
    };
    use kg_domain::{DiffAnnotation, DiffNote, DiffScope, DiffSide, ThreadId};
    use kg_kit::component::input::{InputState, TextareaState};
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet, HashMap};
    use std::rc::Rc;
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(super) enum Pane {
        File,
        Files,
    }
    pub(in crate::kagan) struct Review {
        pub(in crate::kagan) key: Option<ThreadKey>,
        pub(in crate::kagan) thread: ThreadId,
        pub(in crate::kagan) scope: DiffScope,
        pub(in crate::kagan) path: String,
        pub(in crate::kagan) repo: Option<String>,
        pub(in crate::kagan) worktree: Option<std::path::PathBuf>,
        pub(super) window: AnyWindowHandle,
        pub(super) search: Entity<InputState>,
        pub(super) _search_watch: Subscription,
        pub(super) match_at: Option<usize>,
        pub(super) match_row: Option<usize>,
        pub(super) searching: Option<()>,
        pub(super) selecting: Option<()>,
        pub(super) focus: FocusHandle,
        pub(in crate::kagan) renamed_from: Option<String>,
        pub(super) notice: Option<String>,
        pub(super) hunks: Vec<u32>,
        pub(super) at: Option<usize>,
        pub(in crate::kagan) shown: String,
        pub(super) revision: String,
        pub(in crate::kagan) loading: bool,
        pub(super) load: Task<()>,
        pub(in crate::kagan) generation: u64,
        pub(in crate::kagan) rows: Vec<ReviewRow>,
        pub(super) widest_row: Option<usize>,
        pub(super) split: Vec<SplitRow>,
        pub(super) expanded: BTreeSet<u32>,
        pub(super) filter: Entity<InputState>,
        pub(super) _filter_watch: Subscription,
        pub(super) tree: bool,
        pub(in crate::kagan) tree_shown: bool,
        pub(super) pane: Pane,
        pub(super) collapsed: BTreeSet<String>,
        pub(super) tree_focus: Option<String>,
        pub(in crate::kagan) draft: Option<usize>,
        pub(super) drag: Option<(kg_domain::DiffSide, u32)>,
        pub(in crate::kagan) cursor: Option<(kg_domain::DiffSide, u32)>,
        pub(in crate::kagan) anchor: Option<(kg_domain::DiffSide, u32)>,
        pub(in crate::kagan) pending_scroll: Option<(DiffSide, u32)>,
        pub(super) scroll: ScrollHandle,
        pub(super) list_scroll: UniformListScrollHandle,
    }
    impl Review {
        pub(super) fn list_scroll_for(scroll: &ScrollHandle) -> UniformListScrollHandle {
            UniformListScrollHandle(Rc::new(RefCell::new(UniformListScrollState {
                base_handle: scroll.clone(),
                ..UniformListScrollState::default()
            })))
        }
        pub(super) fn scroll_to(&self, row: usize, uniform: bool, top: bool) {
            if uniform {
                self.list_scroll.scroll_to_item(
                    row,
                    if top {
                        ScrollStrategy::Top
                    } else {
                        ScrollStrategy::Nearest
                    },
                );
            } else if top {
                self.scroll.scroll_to_top_of_item(row);
            } else {
                self.scroll.scroll_to_item(row);
            }
        }
    }
    #[derive(Default)]
    pub(in crate::kagan) struct Drafts(pub(super) BTreeMap<ThreadId, Notes>);
    impl Drafts {
        pub(in crate::kagan) fn prune<'a>(&mut self, live: impl IntoIterator<Item = &'a ThreadId>) {
            let live: std::collections::HashSet<&ThreadId> = live.into_iter().collect();
            self.0.retain(|thread, _| live.contains(thread));
        }
        pub(super) fn has_notes(&self, thread: &ThreadId, scope: DiffScope, path: &str) -> bool {
            self.0.get(thread).is_some_and(|notes| {
                notes
                    .saved
                    .iter()
                    .any(|note| note.scope == scope && note.path == path)
                    || notes
                        .pending
                        .iter()
                        .any(|draft| draft.note.scope == scope && draft.note.path == path)
            })
        }
    }
    #[derive(Default)]
    pub(super) struct Notes {
        pub(super) saved: Vec<DiffNote>,
        pub(super) discarded: Vec<DiffNote>,
        pub(super) pending: Vec<Draft>,
        by_line: HashMap<(DiffScope, DiffSide, u32), HashMap<String, Vec<usize>>>,
    }
    impl Notes {
        pub(super) fn add_saved(&mut self, note: DiffNote) {
            let key = (note.scope, note.side, note.end);
            let path = note.path.clone();
            let index = self.saved.len();
            self.saved.push(note);
            self.by_line
                .entry(key)
                .or_default()
                .entry(path)
                .or_default()
                .push(index);
        }
        pub(super) fn saved_for(
            &self,
            scope: DiffScope,
            path: &str,
            side: DiffSide,
            number: u32,
        ) -> &[usize] {
            self.by_line
                .get(&(scope, side, number))
                .and_then(|paths| paths.get(path))
                .map_or(&[], Vec::as_slice)
        }
        pub(super) fn rebuild_index(&mut self) {
            self.by_line.clear();
            for (index, note) in self.saved.iter().enumerate() {
                self.by_line
                    .entry((note.scope, note.side, note.end))
                    .or_default()
                    .entry(note.path.clone())
                    .or_default()
                    .push(index);
            }
        }
        pub(super) fn clear_saved(&mut self) {
            self.saved.clear();
            self.by_line.clear();
        }
        pub(super) fn discard_saved(&mut self) {
            self.discarded = std::mem::take(&mut self.saved);
            self.by_line.clear();
        }
        pub(super) fn restore_discarded(&mut self) {
            self.saved.append(&mut self.discarded);
            self.rebuild_index();
        }
        pub(super) fn remove_saved(&mut self, index: usize) {
            if index < self.saved.len() {
                self.saved.remove(index);
                self.rebuild_index();
            }
        }
    }
    pub(super) struct Draft {
        pub(super) input: gpui::Entity<TextareaState>,
        pub(super) _watch: Subscription,
        pub(super) note: DiffNote,
    }
    #[derive(Default)]
    pub(in crate::kagan) struct AgentAnnotations {
        pub(super) by_thread: BTreeMap<ThreadId, ThreadAnnotations>,
        #[cfg(feature = "desktop")]
        pub(super) next: u64,
    }
    impl AgentAnnotations {
        pub(in crate::kagan) fn prune<'a>(&mut self, live: impl IntoIterator<Item = &'a ThreadId>) {
            let live: std::collections::HashSet<&ThreadId> = live.into_iter().collect();
            self.by_thread.retain(|thread, _| live.contains(thread));
        }
    }
    #[derive(Default)]
    pub(super) struct ThreadAnnotations {
        pub(super) annotations: Vec<DiffAnnotation>,
        pub(super) by_file: HashMap<DiffScope, HashMap<String, FileAnnotations>>,
    }
    #[derive(Default)]
    pub(super) struct FileAnnotations {
        pub(super) count: usize,
        pub(super) by_line: HashMap<(DiffSide, u32), Vec<usize>>,
    }
}
mod open {
    use super::ReadExpect;
    use super::rows::{hunk_rows, review_rows, widest_row};
    use super::text::{layout, notice, renamed_from};
    use crate::kagan::Kagan;
    use crate::kagan::changes::query;
    use crate::kagan::changes::state::FileRef;
    use crate::kagan::review::model::{Pane, Review};
    use crate::kagan::screen::state::Center;
    use gpui::{AppContext as _, Context, ScrollHandle, Task, Window};
    use kg_domain::{DiffOp, Op, OpError, OpResult};
    use kg_kit::component::input::InputState;
    use std::collections::BTreeSet;
    impl Kagan {
        pub(crate) fn open_review(
            &mut self,
            target: FileRef,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let Some(key) = self.changes.key.clone() else {
                return;
            };
            let thread = key.thread.clone();
            let FileRef {
                repo,
                worktree,
                path,
            } = target;
            if self.screen.review().is_none() {
                self.screen.remember_center(window, cx);
            }
            let search = cx.new(|cx| InputState::new(window, cx).placeholder("Find in file"));
            let search_watch = cx.observe(&search, |this, _, cx| {
                if let Some(review) = this.screen.review_mut() {
                    review.match_at = None;
                    review.match_row = None;
                }
                cx.notify();
            });
            let focus = cx.focus_handle().tab_stop(true);
            self.changes.selected = Some(crate::kagan::changes::file_key(repo.as_deref(), &path));
            let renamed = self
                .changes
                .files(repo.as_deref())
                .iter()
                .find(|file| file.path == path)
                .and_then(renamed_from);
            let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter files"));
            let filter_watch = cx.observe(&filter, |_, _, cx| cx.notify());
            let draft = self
                .review_drafts
                .active(&thread, self.changes.scope, &path);
            let scroll = ScrollHandle::new();
            let list_scroll = Review::list_scroll_for(&scroll);
            self.open_center(
                Center::Review(Box::new(Review {
                    key: Some(key),
                    thread,
                    scope: self.changes.scope,
                    path,
                    repo,
                    worktree,
                    window: window.window_handle(),
                    search,
                    _search_watch: search_watch,
                    match_at: None,
                    match_row: None,
                    searching: None,
                    selecting: None,
                    focus,
                    renamed_from: renamed,
                    notice: None,
                    hunks: Vec::new(),
                    at: None,
                    shown: String::new(),
                    revision: String::new(),
                    loading: false,
                    load: Task::ready(()),
                    generation: 0,
                    rows: Vec::new(),
                    widest_row: None,
                    split: Vec::new(),
                    expanded: BTreeSet::new(),
                    filter,
                    _filter_watch: filter_watch,
                    tree: true,
                    tree_shown: true,
                    pane: Pane::File,
                    collapsed: BTreeSet::new(),
                    tree_focus: None,
                    draft,
                    drag: None,
                    cursor: None,
                    anchor: None,
                    pending_scroll: None,
                    scroll,
                    list_scroll,
                })),
                window,
                cx,
            );
            self.focus_review(window, cx);
            self.load_viewed_marks(cx);
            self.sync_panels_keeping_widths(window, cx);
            self.refresh_review(cx);
            cx.notify();
        }
        fn load_viewed_marks(&mut self, cx: &mut Context<Self>) {
            if self.changes.viewed_checking.is_some() {
                return;
            }
            let loaded = crate::kagan::layout::read::<std::collections::BTreeMap<String, String>>(
                kg_domain::prefs::REVIEW_VIEWED,
                cx,
            );
            cx.spawn(async move |this, cx| {
                let Ok(marks) = loaded.await else {
                    return;
                };
                let marks = marks.unwrap_or_default();
                _ = this.update(cx, |this, cx| {
                    if this.changes.viewed_checking.is_none() {
                        this.changes.viewed = marks;
                        this.changes.viewed_checking = Some(false);
                        this.validate_viewed(cx);
                        if this.screen.review().is_some_and(|review| !review.loading) {
                            this.invalidate_viewed(cx);
                        }
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        pub(in crate::kagan) fn focus_review(&self, window: &mut Window, cx: &mut Context<Self>) {
            if let Some(review) = self.screen.review() {
                window.focus(&review.focus, cx);
            }
        }
        pub(in crate::kagan) fn refresh_review(&mut self, cx: &mut Context<Self>) {
            let base = self.changes.base.clone();
            let rev = self.changes.rev.clone();
            let Some(review) = self.screen.review_mut() else {
                return;
            };
            if review.loading {
                return;
            }
            review.loading = true;
            review.generation = review.generation.wrapping_add(1);
            let expect = ReadExpect {
                generation: review.generation,
                thread: review.thread.clone(),
                scope: review.scope,
                path: review.path.clone(),
                worktree: review.worktree.clone(),
            };
            let op = Op::Diff(DiffOp::Show {
                query: query(
                    expect.thread.clone(),
                    expect.scope,
                    expect.worktree.clone().into_iter().collect(),
                    base,
                    rev,
                ),
                path: expect.path.clone(),
            });
            let shown = crate::kagan::dispatch::send(op, cx);
            let window = review.window;
            review.load = cx.spawn(async move |this, cx| {
                let shown = shown.await;
                _ = cx.update_window(window, |_, window, cx| {
                    _ = this.update(cx, |this, cx| {
                        this.apply_review(&expect, shown, window, cx);
                    });
                });
            });
        }
        fn apply_review(
            &mut self,
            expect: &ReadExpect,
            shown: Result<OpResult, OpError>,
            _window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let Some(review) = self.screen.review_mut() else {
                return;
            };
            if review.generation != expect.generation
                || review.thread != expect.thread
                || review.scope != expect.scope
                || review.path != expect.path
                || review.worktree != expect.worktree
            {
                return;
            }
            match shown {
                Ok(OpResult::DiffFile(view)) if view.path == review.path => {
                    if review.revision == view.revision && !review.rows.is_empty() {
                        review.loading = false;
                        self.resolve_review_scroll(cx);
                        return;
                    }
                    if review.revision != view.revision {
                        review.expanded.clear();
                    }
                    review.revision.clone_from(&view.revision);
                    review.rows = review_rows(&view);
                    review.widest_row = widest_row(&review.rows);
                    review.split = super::rows::split_rows(&review.rows);
                    if review.cursor.is_none() {
                        review.cursor = super::lines::line_keys(&review.rows).first().copied();
                        review.anchor = review.cursor;
                    }
                    review.notice = notice(&view);
                    let (text, _) = layout(&view);
                    review.hunks = hunk_rows(&review.rows, &view.hunks);
                    let text_changed = text != review.shown;
                    if text_changed {
                        review.at = None;
                        review.shown.clone_from(&text);
                        review.match_at = None;
                    }
                }
                Ok(_) => review.notice = Some("Could not read this file.".to_owned()),
                Err(error) => review.notice = Some(format!("Could not read this file: {error}")),
            }
            review.loading = false;
            self.resolve_review_scroll(cx);
            self.invalidate_viewed(cx);
            cx.notify();
        }
    }
    #[cfg(test)]
    impl Kagan {
        pub(crate) fn apply_unchanged_review_at_for_test(
            &mut self,
            line: (kg_domain::DiffSide, u32),
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> Option<(kg_domain::DiffSide, u32)> {
            let review = self.screen.review_mut()?;
            review.pending_scroll = Some(line);
            let expect = ReadExpect {
                generation: review.generation,
                thread: review.thread.clone(),
                scope: review.scope,
                path: review.path.clone(),
                worktree: review.worktree.clone(),
            };
            let view = kg_domain::DiffFileView {
                path: expect.path.clone(),
                revision: review.revision.clone(),
                binary: false,
                truncated: false,
                too_large: false,
                file: None,
                added: 0,
                removed: 0,
                hunks: Vec::new(),
            };
            self.apply_review(&expect, Ok(OpResult::DiffFile(view)), window, cx);
            self.screen
                .review()
                .and_then(|review| review.pending_scroll)
        }
    }
}
mod render {
    use super::{
        AddComment, CONTEXT, CloseReview, ExtendNextLine, ExtendPrevLine, FindInDiff, NextChange,
        NextFile, NextLine, NextMatch, PrevChange, PrevFile, PrevLine, PrevMatch, SendReview,
        ToggleSplit, ToggleViewed, ToggleWrap, change_position,
    };
    use crate::design::{IconButton, SpaceStep, fixed, space};
    use crate::kagan::actions::NAV_CONTEXT;
    use crate::kagan::review::model::{Pane, Review};
    use crate::kagan::review::rows::ReviewRow;
    use crate::kagan::{Kagan, dispatch};
    use crate::theme::TypeScale as _;
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::prelude::FluentBuilder as _;
    use gpui::{
        AnyElement, App, Context, InteractiveElement as _, IntoElement,
        ListHorizontalSizingBehavior, ParentElement as _, Role, StatefulInteractiveElement as _,
        Styled as _, Window, div, px, uniform_list,
    };
    use kg_domain::Op;
    use kg_kit::component::input::{Copy, Input, SelectAll};
    use kg_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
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
                        this.close_review(window, cx);
                    }
                }))
                .on_action(cx.listener(|this, _: &NextChange, _, cx| {
                    this.next_change(cx);
                }))
                .on_action(cx.listener(|this, _: &PrevChange, _, cx| {
                    this.prev_change(cx);
                }))
                .on_action(
                    cx.listener(|this, _: &FindInDiff, window, cx| this.find_in_review(window, cx)),
                )
                .on_action(cx.listener(|this, _: &NextLine, _, cx| {
                    this.move_comment_cursor(true, false, cx);
                }))
                .on_action(cx.listener(|this, _: &PrevLine, _, cx| {
                    this.move_comment_cursor(false, false, cx);
                }))
                .on_action(cx.listener(|this, _: &ExtendNextLine, _, cx| {
                    this.move_comment_cursor(true, true, cx);
                }))
                .on_action(cx.listener(|this, _: &ExtendPrevLine, _, cx| {
                    this.move_comment_cursor(false, true, cx);
                }))
                .on_action(cx.listener(|this, _: &AddComment, window, cx| {
                    this.comment_on_cursor(window, cx);
                }))
                .on_action(cx.listener(|this, _: &NextMatch, _, cx| {
                    this.search_match(true, cx);
                }))
                .on_action(cx.listener(|this, _: &PrevMatch, _, cx| {
                    this.search_match(false, cx);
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
                            (!narrow && review.tree_shown)
                                || (narrow && review.pane == Pane::Files),
                            |row| row.child(self.review_tree(narrow, window, cx)),
                        ),
                })
                .child(self.review_comments(cx))
                .into_any_element()
        }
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
                        .child(self.review_actions(review, cx)),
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
}
pub(super) mod state {
    use super::text::renamed_from;
    use crate::kagan::Kagan;
    use gpui::{Context, Window};
    impl Kagan {
        pub(in crate::kagan) fn close_review(
            &mut self,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if let Some(review) = self.screen.review_mut()
                && review.selecting.take().is_some()
            {
                window.focus(&review.focus, cx);
                cx.notify();
                return;
            }
            if let Some(review) = self.screen.review_mut()
                && review.searching.take().is_some()
            {
                window.focus(&review.focus, cx);
                cx.notify();
                return;
            }
            self.leave_review(window, cx);
        }
        pub(in crate::kagan) fn leave_review(
            &mut self,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if self.screen.review().is_none() {
                return;
            }
            self.close_center(cx);
            self.read_shown(cx);
            self.sync_panels_keeping_widths(window, cx);
            self.announce_questions(window, cx);
            self.return_focus(crate::kagan::screen::FocusReturn::Center, window, cx);
            cx.notify();
        }
        pub(in crate::kagan) fn sync_review_after_changes(&mut self, cx: &mut Context<Self>) {
            let Some(review) = self.screen.review() else {
                return;
            };
            let path = review.path.clone();
            let repo = review.repo.clone();
            let worktree = self.changes.worktree_for(repo.as_deref());
            let moved = review.worktree != worktree;
            let files = self.changes.files(repo.as_deref()).to_vec();
            let next = files
                .iter()
                .find(|file| file.path == path)
                .or_else(|| files.first())
                .cloned();
            if let Some(file) = next {
                if let Some(review) = self.screen.review_mut() {
                    if review.path != file.path || review.scope != self.changes.scope || moved {
                        let draft = self.review_drafts.active(
                            &review.thread,
                            self.changes.scope,
                            &file.path,
                        );
                        review.retarget(
                            self.changes.scope,
                            file.path.clone(),
                            renamed_from(&file),
                            draft,
                        );
                    }
                    review.worktree = worktree;
                    review.renamed_from = renamed_from(&file);
                    self.changes.selected =
                        Some(crate::kagan::changes::file_key(repo.as_deref(), &file.path));
                }
            } else {
                self.close_center(cx);
                self.read_shown(cx);
                self.changes.selected = None;
            }
            cx.notify();
        }
        pub(in crate::kagan) fn next_change(&mut self, cx: &mut Context<Self>) {
            let Some(review) = self.screen.review_mut() else {
                return;
            };
            let Some(last) = review.hunks.len().checked_sub(1) else {
                return;
            };
            let at = review.at.map_or(0, |at| (at + 1).min(last));
            self.go_to_change(at, cx);
        }
        pub(in crate::kagan) fn prev_change(&mut self, cx: &mut Context<Self>) {
            let Some(review) = self.screen.review_mut() else {
                return;
            };
            if review.hunks.is_empty() {
                return;
            }
            let at = review.at.map_or(0, |at| at.saturating_sub(1));
            self.go_to_change(at, cx);
        }
        pub(in crate::kagan) fn move_comment_cursor(
            &mut self,
            forward: bool,
            extend: bool,
            cx: &mut Context<Self>,
        ) {
            let side_by_side = self.review_side_by_side(cx);
            let virtual_rows = self.review_virtual_rows(cx);
            let Some(review) = self.screen.review_mut() else {
                return;
            };
            let Some((next, row)) = super::lines::step_line(&review.rows, review.cursor, forward)
            else {
                return;
            };
            if !extend || review.anchor.is_none() {
                review.anchor = Some(next);
            }
            review.cursor = Some(next);
            let row = if side_by_side {
                super::split::split_row_in(&review.split, row).unwrap_or(row)
            } else {
                row
            };
            review.scroll_to(row, virtual_rows, false);
            cx.notify();
        }
        pub(in crate::kagan) fn comment_on_cursor(
            &mut self,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let Some(review) = self.screen.review() else {
                return;
            };
            let Some(cursor) = review.cursor else {
                return;
            };
            let anchor = review.anchor.unwrap_or(cursor);
            let lines = super::lines::line_keys(&review.rows);
            let at = |key: (kg_domain::DiffSide, u32)| lines.iter().position(|line| *line == key);
            let (start, end) = match (at(anchor), at(cursor)) {
                (Some(_), Some(_)) if anchor.0 != cursor.0 => (cursor, cursor),
                (Some(from), Some(to)) if from > to => (cursor, anchor),
                (Some(_), Some(_)) => (anchor, cursor),
                _ => (cursor, cursor),
            };
            self.begin_comment(start.0, start.1.min(end.1), start.1.max(end.1), window, cx);
        }
        fn go_to_change(&mut self, at: usize, cx: &mut Context<Self>) {
            let side_by_side = self.review_side_by_side(cx);
            let virtual_rows = self.review_virtual_rows(cx);
            let Some(review) = self.screen.review_mut() else {
                return;
            };
            review.at = Some(at);
            let row = review.hunks[at] as usize;
            let row = if side_by_side {
                super::split::split_row_in(&review.split, row).unwrap_or(row)
            } else {
                row
            };
            review.scroll_to(row, virtual_rows, true);
            cx.notify();
        }
    }
}
fn change_position(review: &Review) -> String {
    match (review.hunks.len(), review.at) {
        (0, _) => "No line changes".to_owned(),
        (count, Some(at)) => format!("Change {} of {count}", at + 1),
        (count, None) => format!("{count} change{}", if count == 1 { "" } else { "s" }),
    }
}

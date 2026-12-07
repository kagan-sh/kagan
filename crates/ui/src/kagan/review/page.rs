use super::{Kagan, renamed_from};
use crate::kagan::changes::{counts, files_label};
use crate::kagan::controls::Selected;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};

use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};
use kg_core::Workspace;
use kg_domain::{DiffOp, DiffScope, Op, OpResult};

impl Kagan {
    // The three segments are the Tab stops; the row reports their focus as one named group.
    fn review_scope_row(
        window: &mut Window,
        review: &super::Review,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let scope_focus = crate::kagan::focus_group(window, cx, "review-scope-focus");
        let mut scopes = super::super::controls::segments(cx);
        for (scope, label) in [
            (DiffScope::Uncommitted, "Uncommitted"),
            (DiffScope::Branch, "Branch"),
            (DiffScope::Commit, "Last commit"),
        ] {
            let selected = review.scope == scope;
            scopes = scopes.child(super::super::controls::control(
                ElementId::Name(format!("review-scope-{label}").into()),
                Facts {
                    selected: Some(selected),
                    ..Facts::button(label)
                },
                super::super::controls::segment(
                    ElementId::Name(format!("button-review-scope-{label}").into()),
                    if selected {
                        Selected::Yes
                    } else {
                        Selected::No
                    },
                    cx,
                )
                .label(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_scope(scope, cx);
                    this.focus_review(window, cx);
                })),
            ));
        }
        scopes
            .ui_report_as(Facts {
                role: gpui_kit::Role::RadioGroup,
                focus: Some(scope_focus),
                ..Facts::button("Diff scope")
            })
            .into_any_element()
    }

    pub(super) fn review_summary(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(review) = self.screen.review() else {
            return div().into_any_element();
        };
        let name = self
            .shown_project(cx)
            .and_then(|id| {
                self.sidebar
                    .read(cx)
                    .project(&id)
                    .map(|project| project.name.clone())
            })
            .unwrap_or_default();
        let added: u32 = self.changes.files.iter().map(|file| file.added).sum();
        let removed: u32 = self.changes.files.iter().map(|file| file.removed).sum();
        let count = self.changes.files.len();
        let viewed = self
            .changes
            .files
            .iter()
            .filter(|file| self.is_viewed(&file.path, cx))
            .count();
        let scopes = Self::review_scope_row(window, review, cx);
        v_flex()
            .flex_none()
            .px_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .h_11()
                    .gap_3()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .type_body(cx)
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(name),
                    )
                    .child(div().flex_none().child(scopes))
                    .child(super::actions::tool(
                        "review-close",
                        gpui_kit::assets::IconName::X,
                        "Close",
                        &review.focus,
                        super::CloseReview,
                        cx,
                    )),
            )
            .child(
                h_flex()
                    .pb_2()
                    .gap_2()
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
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
            .into_any_element()
    }

    fn viewed_key(&self, path: &str, cx: &Context<Self>) -> Option<String> {
        let project = self.shown_project(cx)?;
        let scope = self.screen.review()?.scope;
        Some(format!("{project}:{scope:?}:{path}"))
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
            super::super::layout::save(kg_domain::prefs::REVIEW_VIEWED, &self.changes.viewed, cx);
        }
    }

    pub(in crate::kagan) fn validate_viewed(&mut self, cx: &mut Context<Self>) {
        if self.changes.viewed_checking != Some(false) {
            return;
        }
        let Some(review) = self.screen.review() else {
            return;
        };
        let thread = review.thread.clone();
        let scope = review.scope;
        let checks: Vec<_> = self
            .changes
            .files
            .iter()
            .filter_map(|file| {
                let key = self.viewed_key(&file.path, cx)?;
                let mark = self.changes.viewed.get(&key)?.clone();
                let task = Workspace::dispatch(
                    Op::Diff(DiffOp::Show {
                        query: super::super::changes::query(thread.clone(), scope),
                        path: file.path.clone(),
                    }),
                    cx,
                );
                Some((key, mark, task))
            })
            .collect();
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
                    super::super::layout::save(
                        kg_domain::prefs::REVIEW_VIEWED,
                        &this.changes.viewed,
                        cx,
                    );
                    cx.notify();
                }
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
        super::super::layout::save(kg_domain::prefs::REVIEW_VIEWED, &self.changes.viewed, cx);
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
        let Some(review) = self.screen.review_mut() else {
            return;
        };
        let Some(file) = self.changes.files.iter().find(|file| file.path == path) else {
            return;
        };
        if review.path == file.path {
            review.pane = super::Pane::File;
            cx.notify();
            return;
        }
        let draft = self
            .review_drafts
            .active(&review.thread, review.scope, &file.path);
        review.pane = super::Pane::File;
        review.retarget(review.scope, file.path.clone(), renamed_from(file), draft);
        self.changes.selected = Some(file.path.clone());
        self.refresh_review(cx);
        cx.notify();
    }
}

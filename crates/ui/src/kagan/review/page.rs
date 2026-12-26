use super::{Kagan, renamed_from};
use crate::design::{ROW_TWO_LINE, SpaceScale as _, SpaceStep, space};
use crate::kagan::changes::counts::{counts, files_label};
use crate::kagan::review::model::{Pane, Review};
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::prelude::FluentBuilder as _;
use kg_kit::component::{ActiveTheme as _, h_flex};
use std::collections::{BTreeMap, BTreeSet};

use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_domain::{DiffOp, DiffScope, DiffStatus, Op, OpResult};

impl Kagan {
    // The three segments are one shared segmented choice; each segment is its own named stop.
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

    pub(super) fn review_summary(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
            crate::kagan::layout::save(kg_domain::prefs::REVIEW_VIEWED, &self.changes.viewed, cx);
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
        self.changes.selected = Some(crate::kagan::changes::file_key(repo.as_deref(), &file.path));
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

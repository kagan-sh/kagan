use super::text::{layout, notice, renamed_from};
use crate::kagan::screen::state::Center;

use std::collections::BTreeSet;

use gpui::{AppContext as _, Context, ScrollHandle, Task, Window};
use kg_domain::{DiffOp, Op, OpError, OpResult};
use kg_kit::component::input::InputState;

use super::rows::{hunk_rows, review_rows, widest_row};

use super::ReadExpect;
use crate::kagan::Kagan;
use crate::kagan::changes::query;
use crate::kagan::changes::state::FileRef;
use crate::kagan::review::model::{Pane, Review};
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
                syntax: super::syntax::Syntax::default(),
                syntax_revision: String::new(),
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
        self.slots.replaced.forget_review();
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
        self.deliver_review(cx);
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
        let renamed = review.renamed_from.clone();
        review.load = cx.spawn(async move |this, cx| {
            let shown = shown.await;
            let syntax = fresh_syntax(&this, cx, &expect, &shown, renamed).await;
            _ = cx.update_window(window, |_, window, cx| {
                _ = this.update(cx, |this, cx| {
                    this.apply_review(&expect, shown, syntax, window, cx);
                });
            });
        });
    }

    fn apply_review(
        &mut self,
        expect: &ReadExpect,
        shown: Result<OpResult, OpError>,
        syntax: Option<super::syntax::Syntax>,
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
                if let Some(syntax) = syntax {
                    review.syntax = syntax;
                    review.syntax_revision.clone_from(&view.revision);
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

async fn fresh_syntax(
    this: &gpui::WeakEntity<Kagan>,
    cx: &mut gpui::AsyncApp,
    expect: &ReadExpect,
    shown: &Result<OpResult, OpError>,
    renamed: Option<String>,
) -> Option<super::syntax::Syntax> {
    let Ok(OpResult::DiffFile(view)) = shown else {
        return None;
    };
    if view.path != expect.path || view.binary || view.truncated || view.too_large {
        return None;
    }
    let kept = this
        .read_with(cx, |kagan, _| {
            kagan.screen.review().is_some_and(|review| {
                review.path == expect.path && review.syntax_revision == view.revision
            })
        })
        .unwrap_or(false);
    if kept {
        return None;
    }
    let view = view.clone();
    let path = view.path.clone();
    Some(
        cx.background_spawn(
            async move { super::syntax::captures(&view, &path, renamed.as_deref()) },
        )
        .await,
    )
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
        self.apply_review(&expect, Ok(OpResult::DiffFile(view)), None, window, cx);
        self.screen
            .review()
            .and_then(|review| review.pending_scroll)
    }
}

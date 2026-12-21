use crate::theme::TypeScale as _;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, Context, DismissEvent, Entity, FocusHandle, Focusable as _, Hsla, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, SharedString, Styled as _, Subscription, Task,
    Window, actions, div, px,
};
use kg_domain::{
    DiffFile, DiffOp, DiffQuery, DiffScope, DiffStatus, Op, OpResult, RepoNote, RepoWorktree,
    ThreadId,
};
use kg_kit::component::menu::PopupMenu;
use kg_kit::component::{ActiveTheme as _, h_flex};

use super::Kagan;
use super::ThreadKey;
use super::right::{self, Tab};
use super::throttle::Throttle;
use crate::design::{SpaceStep, space};
use crate::theme;
use crate::ui_observe::UiObserveExt as _;

pub(crate) const POLL: Duration = Duration::from_secs(2);

actions!(changes, [ActivateChange]);

pub(crate) fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("enter", ActivateChange, Some("ChangeRow")),
        KeyBinding::new("space", ActivateChange, Some("ChangeRow")),
    ]
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Section {
    pub(super) name: String,
    pub(super) worktree: Option<PathBuf>,
    pub(super) worktrees: Vec<RepoWorktree>,
    pub(super) files: Vec<DiffFile>,
    pub(super) added: u32,
    pub(super) removed: u32,
    pub(super) note: Option<RepoNote>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct FileRef {
    pub(super) repo: Option<String>,
    pub(super) worktree: Option<PathBuf>,
    pub(super) path: String,
}

impl From<String> for FileRef {
    fn from(path: String) -> Self {
        Self {
            repo: None,
            worktree: None,
            path,
        }
    }
}

impl From<&str> for FileRef {
    fn from(path: &str) -> Self {
        Self::from(path.to_owned())
    }
}

impl FileRef {
    pub(super) fn key(&self) -> String {
        file_key(self.repo.as_deref(), &self.path)
    }

    pub(super) fn element_id(&self) -> String {
        format!("change-{}", self.key())
    }
}

pub(super) fn file_key(repo: Option<&str>, path: &str) -> String {
    match repo {
        Some(name) => format!("{name}/{path}"),
        None => path.to_owned(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LoadState {
    Idle,
    Reading,
    Reload,
}

pub(super) struct Changes {
    pub(super) key: Option<ThreadKey>,
    pub(super) scope: DiffScope,
    pub(super) base: Option<String>,
    pub(super) rev: Option<String>,
    pub(super) worktree: Option<PathBuf>,
    pub(super) sections: Vec<Section>,
    pub(super) single: bool,
    pub(super) repository: bool,
    pub(super) error: Option<String>,
    pub(super) selected: Option<String>,
    pub(super) viewed: BTreeMap<String, String>,
    pub(super) viewed_checking: Option<bool>,
    pub(super) viewed_check: Task<()>,
    // Reusing handles across list reloads preserves keyboard focus.
    focus: BTreeMap<String, FocusHandle>,
    folded: BTreeSet<String>,
    pub(super) menu: Option<(String, Entity<PopupMenu>, Subscription)>,
    loading: LoadState,
    load: Task<()>,
    badge_thread: Option<ThreadId>,
    badge: Throttle,
}

impl Changes {
    pub(super) fn new() -> Self {
        Self {
            key: None,
            scope: DiffScope::Uncommitted,
            base: None,
            rev: None,
            worktree: None,
            sections: Vec::new(),
            single: true,
            repository: true,
            error: None,
            selected: None,
            viewed: BTreeMap::new(),
            viewed_checking: None,
            viewed_check: Task::ready(()),
            focus: BTreeMap::new(),
            folded: BTreeSet::new(),
            menu: None,
            loading: LoadState::Idle,
            load: Task::ready(()),
            badge_thread: None,
            badge: Throttle::new(POLL),
        }
    }

    pub(super) fn thread(&self) -> Option<&ThreadId> {
        self.key.as_ref().map(|key| &key.thread)
    }

    pub(super) fn files(&self, repo: Option<&str>) -> &[DiffFile] {
        let section = if self.single {
            self.sections.first()
        } else {
            let Some(repo) = repo else {
                return &[];
            };
            self.sections.iter().find(|section| section.name == repo)
        };
        section.map_or(&[], |section| section.files.as_slice())
    }

    pub(super) fn worktree_for(&self, repo: Option<&str>) -> Option<PathBuf> {
        let repo = repo?;
        self.sections
            .iter()
            .find(|section| section.name == repo)
            .and_then(|section| section.worktree.clone())
    }

    pub(super) fn total_files(&self) -> usize {
        self.sections
            .iter()
            .map(|section| section.files.len())
            .sum()
    }

    pub(super) fn is_folded(&self, name: &str) -> bool {
        self.folded.contains(name)
    }

    pub(super) fn open_target(&self) -> Option<FileRef> {
        let selected = self.selected.as_deref();
        let mut fallback = None;
        for section in &self.sections {
            let repo = (!self.single).then(|| section.name.clone());
            for file in &section.files {
                let target = FileRef {
                    repo: repo.clone(),
                    worktree: section.worktree.clone(),
                    path: file.path.clone(),
                };
                if Some(target.key().as_str()) == selected {
                    return Some(target);
                }
                if fallback.is_none() {
                    fallback = Some(target);
                }
            }
        }
        fallback
    }

    #[cfg(test)]
    pub(super) fn focus_of(&self, path: &str) -> Option<&FocusHandle> {
        self.focus.get(path)
    }
}

pub(super) fn query(
    thread: ThreadId,
    scope: DiffScope,
    worktrees: Vec<PathBuf>,
    base: Option<String>,
    rev: Option<String>,
) -> DiffQuery {
    let mut query = DiffQuery::new(thread, scope);
    query.worktrees = worktrees;
    if base.is_some() {
        query.base = base;
    }
    if rev.is_some() {
        query.rev = rev;
    }
    query
}

impl Changes {
    pub(super) fn file_target(&self, path: &str) -> FileRef {
        for section in &self.sections {
            if section.files.iter().any(|file| file.path == path) {
                return FileRef {
                    repo: (!self.single).then(|| section.name.clone()),
                    worktree: section.worktree.clone(),
                    path: path.to_owned(),
                };
            }
        }
        FileRef {
            repo: None,
            worktree: self.worktree.clone(),
            path: path.to_owned(),
        }
    }
}

pub(super) fn line(
    id: &'static str,
    text: impl Into<SharedString>,
    color: Hsla,
    cx: &App,
) -> impl IntoElement {
    div()
        .id(id)
        .ui_container()
        .type_body(cx)
        .text_color(color)
        .child(text.into())
}

pub(crate) fn note_color(note: &RepoNote, cx: &App) -> Hsla {
    match note {
        RepoNote::NoBase => cx.theme().muted_foreground,
        RepoNote::Failed(_) => cx.theme().danger,
    }
}

pub(super) fn kind(status: DiffStatus) -> &'static str {
    match status {
        DiffStatus::Added => "A",
        DiffStatus::Modified => "M",
        DiffStatus::Deleted => "D",
        DiffStatus::Renamed => "R",
    }
}

fn count_text(count: u32, added: bool) -> String {
    if count == 0 {
        String::new()
    } else if added {
        format!("+{count}")
    } else {
        format!("−{count}")
    }
}

pub(super) fn files_label(count: usize) -> String {
    if count == 1 {
        "1 file".to_owned()
    } else {
        format!("{count} files")
    }
}

pub(super) fn counts(added: u32, removed: u32, cx: &App) -> impl IntoElement {
    h_flex()
        .gap(px(space(SpaceStep::Xs, cx)))
        .type_caption(cx)
        .font_family(cx.theme().mono_font_family.clone())
        .when(added > 0, |line| {
            line.child(
                div()
                    .text_color(theme::added(cx))
                    .child(format!("+{added}")),
            )
        })
        .when(removed > 0, |line| {
            line.child(
                div()
                    .text_color(cx.theme().danger)
                    .child(format!("−{removed}")),
            )
        })
}

fn row_counts(file: &DiffFile) -> Option<SharedString> {
    let added = count_text(file.added, true);
    let removed = count_text(file.removed, false);
    match (added.is_empty(), removed.is_empty()) {
        (true, true) => None,
        (false, true) => Some(added.into()),
        (true, false) => Some(removed.into()),
        (false, false) => Some(format!("{added} {removed}").into()),
    }
}

pub(super) fn poll_open_changes(cx: &mut Context<Kagan>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(POLL).await;
            let open = this.update(cx, |this, cx| {
                if !this.thread_visible(cx) {
                    return;
                }
                if this.screen.review().is_some() {
                    this.load_changes(cx);
                    if this.right_mounted() && right::selected_tab(this, cx) == Some(Tab::Details) {
                        this.load_details(cx);
                    }
                    return;
                }
                if !this.right_mounted() {
                    return;
                }
                match right::selected_tab(this, cx) {
                    Some(Tab::Changes) => this.load_changes(cx),
                    Some(Tab::Details) => this.load_details(cx),
                    _ => {}
                }
            });
            if open.is_err() {
                break;
            }
        }
    })
}

impl Kagan {
    pub(super) fn refresh_closed_changes(&mut self, cx: &mut Context<Self>) {
        if !self.thread_visible(cx) || self.screen.review().is_some() || self.right_mounted() {
            return;
        }
        let Some(thread) = self.shown_thread(cx) else {
            return;
        };
        if self.changes.badge_thread.as_ref() != Some(&thread) {
            self.changes.badge_thread = Some(thread);
            self.changes.badge.reset();
        }
        if !self.changes.badge.fire(
            |this| &mut this.changes.badge,
            Self::refresh_closed_changes,
            cx,
        ) {
            return;
        }
        self.load_changes(cx);
    }

    pub(super) fn load_changes(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.shown_key(cx) else {
            self.changes = Changes::new();
            if self.screen.review().is_some() {
                self.close_center(cx);
            }
            return;
        };
        if self
            .screen
            .review()
            .is_some_and(|review| review.key.as_ref() != Some(&key))
        {
            self.close_center(cx);
        }
        if self.changes.key.as_ref() != Some(&key) {
            let old = self.changes.key.replace(key.clone());
            let moved = old.is_some_and(|old| old.thread == key.thread);
            if moved {
                self.changes.scope = DiffScope::Uncommitted;
                self.right.worktrees.clear();
            }
            self.changes.base = None;
            self.changes.rev = None;
            self.changes.worktree = None;
            self.changes.sections.clear();
            self.changes.selected = None;
            self.changes.error = None;
            self.changes.single = true;
            self.changes.repository = true;
            self.changes.folded.clear();
            self.changes.menu = None;
            cx.notify();
        }
        if self.changes.loading != LoadState::Idle {
            self.changes.loading = LoadState::Reload;
            return;
        }
        self.changes.loading = LoadState::Reading;
        let scope = self.changes.scope;
        let worktrees: Vec<PathBuf> = self.changes.worktree.clone().map_or_else(
            || self.right.worktrees.values().cloned().collect(),
            |worktree| vec![worktree],
        );
        let op = Op::Diff(DiffOp::List {
            query: query(
                key.thread.clone(),
                scope,
                worktrees,
                self.changes.base.clone(),
                self.changes.rev.clone(),
            ),
        });
        let listed = crate::kagan::dispatch::send(op, cx);
        let request = key.clone();
        self.changes.load = cx.spawn(async move |this, cx| {
            let listed = listed.await;
            _ = this.update(cx, |this, cx| {
                this.finish_list_read(request, scope, listed, cx);
            });
        });
    }

    fn finish_list_read(
        &mut self,
        key: ThreadKey,
        scope: DiffScope,
        listed: Result<OpResult, kg_domain::OpError>,
        cx: &mut Context<Self>,
    ) {
        let reload = self.changes.loading == LoadState::Reload;
        self.changes.loading = LoadState::Idle;
        let same = self.shown_key(cx).as_ref() == Some(&key)
            && self.changes.key.as_ref() == Some(&key)
            && self.changes.scope == scope;
        if same && self.apply_changes(key, listed, cx) {
            cx.notify();
        }
        if !same || reload {
            self.load_changes(cx);
        }
    }

    fn apply_changes(
        &mut self,
        key: ThreadKey,
        listed: Result<OpResult, kg_domain::OpError>,
        cx: &mut Context<Self>,
    ) -> bool {
        let (sections, single, repository, error) = match listed {
            Ok(OpResult::Diff(list)) if !list.repos.is_empty() => {
                let sections = list
                    .repos
                    .into_iter()
                    .map(|repo| Section {
                        name: repo.name,
                        worktree: Some(repo.worktree),
                        worktrees: repo.worktrees,
                        files: repo.files,
                        added: repo.added,
                        removed: repo.removed,
                        note: repo.note,
                    })
                    .collect();
                (sections, false, true, None)
            }
            Ok(OpResult::Diff(list)) => {
                let sections = if list.repository {
                    vec![Section {
                        name: String::new(),
                        worktree: None,
                        worktrees: Vec::new(),
                        files: list.files,
                        added: list.added,
                        removed: list.removed,
                        note: None,
                    }]
                } else {
                    Vec::new()
                };
                (sections, true, list.repository, None)
            }
            Ok(_) => (
                Vec::new(),
                true,
                true,
                Some("Could not read the changes.".to_owned()),
            ),
            Err(error) => (
                Vec::new(),
                true,
                true,
                Some(format!("Could not read the changes: {error}")),
            ),
        };
        if self.changes.key.as_ref() == Some(&key)
            && self.changes.single == single
            && self.changes.repository == repository
            && self.changes.error == error
            && self.changes.sections == sections
        {
            if self.screen.review().is_some() {
                self.refresh_review(cx);
            }
            return false;
        }
        self.changes.folded.retain(|name| {
            sections.iter().any(|section| {
                (!section.files.is_empty() || section.note.is_some()) && &section.name == name
            })
        });
        self.changes.key = Some(key);
        self.changes.single = single;
        self.changes.repository = repository;
        self.changes.error = error;
        for section in &sections {
            let repo = (!single).then_some(section.name.as_str());
            for file in &section.files {
                let key = file_key(repo, &file.path);
                self.changes
                    .focus
                    .entry(key)
                    .or_insert_with(|| cx.focus_handle().tab_stop(true));
            }
        }
        self.changes.sections = sections;
        self.sync_review_after_changes(cx);
        self.refresh_review(cx);
        self.validate_viewed(cx);
        true
    }

    #[cfg(test)]
    pub(crate) fn changes_idle_for_test(&self) -> bool {
        self.changes.loading == LoadState::Idle
    }

    pub(super) fn toggle_repo_fold(&mut self, name: String, cx: &mut Context<Self>) {
        if !self.changes.folded.remove(&name) {
            self.changes.folded.insert(name);
        }
        cx.notify();
    }

    pub(super) fn open_worktree_menu(
        &mut self,
        repo: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.changes.menu.is_some() {
            return;
        }
        let Some(section) = self
            .changes
            .sections
            .iter()
            .find(|section| section.name == repo)
            .cloned()
        else {
            return;
        };
        let owner = cx.entity().downgrade();
        let menu_repo = repo.clone();
        let worktrees = section.worktrees.clone();
        let selected = section.worktree.clone();
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            worktrees
                .iter()
                .enumerate()
                .fold(menu, |menu, (index, worktree)| {
                    menu.item(render::worktree_item(
                        owner.clone(),
                        &menu_repo,
                        index,
                        worktree,
                        selected.as_deref(),
                    ))
                })
        });
        let dismiss = cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, _, cx| {
            this.changes.menu = None;
            cx.notify();
        });
        menu.read(cx).focus_handle(cx).focus(window, cx);
        self.changes.menu = Some((repo, menu, dismiss));
        cx.notify();
    }

    pub(super) fn choose_worktree(
        &mut self,
        repo: String,
        worktree: PathBuf,
        cx: &mut Context<Self>,
    ) {
        self.changes.menu = None;
        self.right.worktrees.insert(repo, worktree);
        self.load_changes(cx);
        cx.notify();
    }

    pub(super) fn set_scope(&mut self, scope: DiffScope, cx: &mut Context<Self>) {
        if self.changes.scope == scope {
            return;
        }
        self.changes.scope = scope;
        self.changes.base = None;
        self.changes.rev = None;
        self.changes.worktree = None;
        for section in &mut self.changes.sections {
            section.files.clear();
            section.added = 0;
            section.removed = 0;
        }
        self.changes.selected = None;
        if let Some(review) = self.screen.review_mut() {
            let draft = self
                .review_drafts
                .active(&review.thread, scope, &review.path);
            let path = review.path.clone();
            let renamed_from = review.renamed_from.clone();
            review.retarget(scope, path, renamed_from, draft);
        }
        self.load_changes(cx);
    }

    pub(super) fn open_selected_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(target) = self.changes.open_target() {
            self.open_review(target, window, cx);
        }
    }

    #[cfg(test)]
    pub(crate) fn change_focus(&self, path: &str) -> Option<FocusHandle> {
        self.changes.focus_of(path).cloned()
    }

    #[cfg(test)]
    pub(crate) fn finish_list_read_for_test(
        &mut self,
        thread: &ThreadId,
        scope: DiffScope,
        listed: Result<OpResult, kg_domain::OpError>,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.shown_key(cx).filter(|key| key.thread == *thread) else {
            return;
        };
        self.finish_list_read(key, scope, listed, cx);
    }
}

mod render;

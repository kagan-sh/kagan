use crate::kagan::review::syntax::Syntax;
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
    // Unchanged text must not reset the editor's cursor during a poll.
    pub(in crate::kagan) shown: String,
    pub(super) revision: String,
    pub(in crate::kagan) loading: bool,
    pub(super) load: Task<()>,
    pub(in crate::kagan) generation: u64,
    pub(in crate::kagan) rows: Vec<ReviewRow>,
    pub(super) widest_row: Option<usize>,
    pub(super) split: Vec<SplitRow>,
    pub(super) syntax: Syntax,
    pub(super) syntax_revision: String,
    pub(super) expanded: BTreeSet<u32>,
    pub(super) filter: Entity<InputState>,
    pub(super) _filter_watch: Subscription,
    pub(super) tree: bool,
    // The file list's column: drawn until the person hides it from the review's `…`.
    pub(in crate::kagan) tree_shown: bool,
    pub(super) pane: Pane,
    pub(super) collapsed: BTreeSet<String>,
    pub(super) tree_focus: Option<String>,
    pub(in crate::kagan) draft: Option<usize>,
    pub(super) drag: Option<(kg_domain::DiffSide, u32)>,
    // The line the keyboard last moved to, and where a range started.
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

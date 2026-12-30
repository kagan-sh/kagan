use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use kg_domain::{
    Event, HostProjection, Link, PendingInteraction, ProjectId, Thread, ThreadId, ThreadIndicator,
    ThreadStatus,
};
use kg_ui_shared::chat::part::Transcript;
use kg_ui_shared::chat::rail::Step;
use kg_ui_shared::chat::search::{ChatMatch, find_matches, fold_query, narrow_matches};
use kg_ui_shared::terminal::soft_keys::SoftKey;
use kg_ui_shared::terminal::touch::ScrollSteps;
use kg_ui_shared::thread_list::{ListOptions, Row, RowSource, sidebar_rows};

use crate::client::ConnectionState;
use crate::navigation::{Navigation, RootTab, Route, ThreadTab};
use crate::theme::{PhoneThemeId, ThemeChoice};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThreadFilter {
    #[default]
    All,
    NeedsYou,
    Working,
    Archived,
}

pub struct PhoneModel {
    pub connection: ConnectionState,
    pub navigation: Navigation,
    pub snapshot: Arc<HostProjection>,
    pub closed_projects: BTreeSet<ProjectId>,
    pub closed_threads: BTreeSet<ThreadId>,
    pub list_options: ListOptions,
    pub thread_filter: ThreadFilter,
    pub theme_id: PhoneThemeId,
    pub theme_choice: ThemeChoice,
    transcripts: BTreeMap<ThreadId, Transcript>,
    last_seqs: BTreeMap<ThreadId, u64>,
    pub search_open: bool,
    pub search_query: String,
    search_matches: Vec<ChatMatch>,
    search_current: Option<usize>,
    last_search_folded: String,
    last_search_rows: usize,
    pub ctrl_active: bool,
    pub scroll_steps: ScrollSteps,
}

impl std::fmt::Debug for PhoneModel {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PhoneModel")
            .field("connection", &self.connection)
            .field("route", self.navigation.current())
            .field("threads", &self.snapshot.threads.len())
            .field("search_open", &self.search_open)
            .field("ctrl_active", &self.ctrl_active)
            .finish_non_exhaustive()
    }
}

impl Default for PhoneModel {
    fn default() -> Self {
        Self {
            connection: ConnectionState::Disconnected,
            navigation: Navigation::new(Route::Pair),
            snapshot: Arc::new(HostProjection::default()),
            closed_projects: BTreeSet::new(),
            closed_threads: BTreeSet::new(),
            list_options: ListOptions::default(),
            thread_filter: ThreadFilter::All,
            theme_id: PhoneThemeId::default(),
            theme_choice: ThemeChoice::default(),
            transcripts: BTreeMap::new(),
            last_seqs: BTreeMap::new(),
            search_open: false,
            search_query: String::new(),
            search_matches: Vec::new(),
            search_current: None,
            last_search_folded: String::new(),
            last_search_rows: 0,
            ctrl_active: false,
            scroll_steps: ScrollSteps::new(),
        }
    }
}

impl PhoneModel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn apply_snapshot(&mut self, snapshot: Arc<HostProjection>) {
        self.snapshot = snapshot;
    }

    #[must_use]
    pub fn thread(&self, id: &ThreadId) -> Option<&Thread> {
        self.snapshot.threads.iter().find(|thread| &thread.id == id)
    }

    #[must_use]
    pub fn active_thread_id(&self) -> Option<&ThreadId> {
        match self.navigation.current() {
            Route::Thread { id, .. } => Some(id),
            Route::Pair | Route::Threads | Route::Root(_) | Route::NewThread => None,
        }
    }

    #[must_use]
    pub fn active_root_tab(&self) -> Option<RootTab> {
        match self.navigation.current() {
            Route::Threads => Some(RootTab::Threads),
            Route::Root(tab) => Some(*tab),
            Route::Pair | Route::NewThread | Route::Thread { .. } => None,
        }
    }

    pub fn set_theme(&mut self, id: PhoneThemeId, choice: ThemeChoice) {
        self.theme_id = id;
        self.theme_choice = choice;
    }

    #[must_use]
    pub fn active_transcript(&self) -> Option<&Transcript> {
        self.active_thread_id()
            .and_then(|id| self.transcripts.get(id))
    }

    #[must_use]
    pub fn transcript(&self, id: &ThreadId) -> Option<&Transcript> {
        self.transcripts.get(id)
    }

    pub fn open_thread(&mut self, id: ThreadId) {
        let link = self.thread(&id).map_or(Link::Acp, |thread| thread.link);
        self.close_search();
        self.ctrl_active = false;
        self.navigation.push(Route::Thread {
            id,
            tab: ThreadTab::default_for(link),
        });
    }

    pub fn go_back(&mut self) -> bool {
        if self.search_open {
            self.close_search();
            return true;
        }
        self.ctrl_active = false;
        self.navigation.pop()
    }

    pub fn toggle_project(&mut self, id: ProjectId) {
        if !self.closed_projects.remove(&id) {
            self.closed_projects.insert(id);
        }
    }

    pub fn seed_events(&mut self, id: &ThreadId, events: &[Event]) {
        let transcript = self.transcripts.entry(id.clone()).or_default();
        transcript.fold_from(events);
        if let Some(last) = events.last() {
            self.last_seqs.insert(id.clone(), last.seq);
        }
        if self.active_thread_id() == Some(id) && self.search_open {
            self.recompute_search();
        }
    }

    pub fn absorb_event(&mut self, id: &ThreadId, event: &Event) -> bool {
        if self
            .last_seqs
            .get(id)
            .is_some_and(|seen| event.seq <= *seen)
        {
            return false;
        }
        self.last_seqs.insert(id.clone(), event.seq);
        let transcript = self.transcripts.entry(id.clone()).or_default();
        let _ = transcript.absorb(event);
        if self.active_thread_id() == Some(id) && self.search_open {
            self.recompute_search();
        }
        true
    }

    #[must_use]
    pub fn visible_rows(&self) -> Vec<Row> {
        let listing = self.snapshot.sidebar();
        let indicators = self.indicators();
        let shown_thread = self.active_thread_id();
        let no_icon = |_: &str| None;
        sidebar_rows(
            &listing,
            &RowSource {
                chosen: None,
                closed: &self.closed_projects,
                closed_threads: &self.closed_threads,
                options: self.list_options,
                shown_thread,
                shown_project: None,
                indicator_source: &indicators,
                custom_icon: &no_icon,
                suppress_selection: false,
            },
        )
    }

    #[must_use]
    pub fn indicators(&self) -> HashMap<ThreadId, ThreadIndicator> {
        let pending = self.snapshot.pending();
        let mut map = HashMap::with_capacity(self.snapshot.threads.len());
        for thread in &self.snapshot.threads {
            let needs = pending.iter().any(|item| item.thread_id == thread.id);
            let runtime = self.snapshot.thread_runtimes.get(&thread.id);
            let busy = runtime.is_some_and(|state| state.busy);
            let indicator = if needs {
                ThreadIndicator::Needs
            } else if thread.status == ThreadStatus::Error {
                ThreadIndicator::Failed
            } else if busy
                || matches!(
                    thread.status,
                    ThreadStatus::Starting | ThreadStatus::Stopping
                )
            {
                ThreadIndicator::Working
            } else if thread.unread() {
                ThreadIndicator::Unread
            } else if thread.status.running() {
                ThreadIndicator::Idle
            } else {
                ThreadIndicator::Ended
            };
            map.insert(thread.id.clone(), indicator);
        }
        map
    }

    #[must_use]
    pub fn pending_for(&self, id: &ThreadId) -> Vec<PendingInteraction> {
        self.snapshot
            .pending()
            .into_iter()
            .filter(|item| &item.thread_id == id)
            .collect()
    }

    #[must_use]
    pub fn all_pending(&self) -> Vec<PendingInteraction> {
        self.snapshot.pending()
    }

    pub fn open_search(&mut self) {
        self.search_open = true;
        self.recompute_search();
    }

    pub fn close_search(&mut self) {
        self.search_open = false;
        self.search_query.clear();
        self.search_matches.clear();
        self.search_current = None;
        self.last_search_folded.clear();
        self.last_search_rows = 0;
    }

    pub fn set_search_query(&mut self, query: String) -> Option<&ChatMatch> {
        self.search_query = query;
        self.recompute_search();
        self.current_match()
    }

    fn recompute_search(&mut self) {
        let Some(active_id) = self.active_thread_id().cloned() else {
            self.search_matches.clear();
            self.search_current = None;
            return;
        };
        let Some(transcript) = self.transcripts.get(&active_id) else {
            self.search_matches.clear();
            self.search_current = None;
            return;
        };
        let rows = &transcript.rows;
        let row_count = rows.len();
        let needle = fold_query(&self.search_query);
        let previous_id = self
            .search_current
            .and_then(|index| self.search_matches.get(index))
            .map(|matched| matched.row_id);
        let can_narrow = !self.last_search_folded.is_empty()
            && self.last_search_rows == row_count
            && needle.contains(&self.last_search_folded);
        let next_matches = if needle.is_empty() {
            Vec::new()
        } else if can_narrow {
            narrow_matches(rows, &self.search_matches, &needle)
        } else {
            find_matches(rows, &needle)
        };
        self.search_matches = next_matches;
        self.last_search_folded = needle;
        self.last_search_rows = row_count;
        if self.search_matches.is_empty() {
            self.search_current = None;
            return;
        }
        let next = previous_id
            .and_then(|id| {
                self.search_matches
                    .iter()
                    .position(|matched| matched.row_id == id)
            })
            .unwrap_or(0);
        self.search_current = Some(next);
    }

    pub fn step_search(&mut self, step: Step) -> Option<&ChatMatch> {
        let len = self.search_matches.len();
        if len == 0 {
            self.search_current = None;
            return None;
        }
        let next = match (self.search_current, step) {
            (None, Step::Next) => 0,
            (None, Step::Previous) => len - 1,
            (Some(at), Step::Next) => (at + 1) % len,
            (Some(at), Step::Previous) => (at + len - 1) % len,
        };
        self.search_current = Some(next);
        self.search_matches.get(next)
    }

    #[must_use]
    pub fn search_matches(&self) -> &[ChatMatch] {
        &self.search_matches
    }

    #[must_use]
    pub fn search_current(&self) -> Option<usize> {
        self.search_current
    }

    #[must_use]
    pub fn current_match(&self) -> Option<&ChatMatch> {
        self.search_current
            .and_then(|index| self.search_matches.get(index))
    }

    pub fn handle_soft_key(&mut self, key: SoftKey, app_cursor: bool) -> Option<String> {
        if key == SoftKey::Ctrl {
            self.ctrl_active = !self.ctrl_active;
            return None;
        }
        let ctrl = self.ctrl_active;
        self.ctrl_active = false;
        key.bytes(ctrl, app_cursor)
    }
}

use std::cell::OnceCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use kg_domain::{
    Event, HostProjection, Link, PendingInteraction, Project, ProjectId, QueuedMessage, Thread,
    ThreadCommand, ThreadId, ThreadIndicator, ThreadOption, ThreadStatus, Visibility,
};
use kg_ui_shared::chat::part::Transcript;
use kg_ui_shared::chat::part::model::{Boundary, Fold, Row as ChatRow, RowKind};
use kg_ui_shared::chat::rail::Step;
use kg_ui_shared::chat::search::{ChatMatch, find_matches, fold_query, narrow_matches};
use kg_ui_shared::terminal::soft_keys::SoftKey;
use kg_ui_shared::terminal::touch::ScrollSteps;
use kg_ui_shared::thread_list::{
    Kind as ListKind, ListOptions, Row, RowSource, ThreadOrder, parent_suffixes, sidebar_rows,
    sort_threads,
};

use crate::client::ConnectionState;
use crate::navigation::{Navigation, RootTab, Route, ThreadTab};
use crate::theme::{PhoneThemeId, ThemeChoice};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AbsorbResult {
    Duplicate,
    Applied { dirty: Option<Range<usize>> },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThreadFilter {
    #[default]
    All,
    NeedsYou,
    Working,
    Archived,
}

impl ThreadFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::NeedsYou, Self::Working, Self::Archived];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::NeedsYou => "Needs you",
            Self::Working => "Working",
            Self::Archived => "Archived",
        }
    }
}

#[derive(Clone)]
pub struct ThreadsCache {
    pub indicators: HashMap<ThreadId, ThreadIndicator>,
    pub thread_index: HashMap<ThreadId, usize>,
    pub rows: Vec<Row>,
    pub project_counts: BTreeMap<ProjectId, usize>,
    pub needs_you_count: usize,
    pub empty_project_count: usize,
    pub hidden_archived_count: usize,
}

impl std::fmt::Debug for ThreadsCache {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ThreadsCache")
            .field("rows", &self.rows.len())
            .field("needs_you_count", &self.needs_you_count)
            .field("empty_project_count", &self.empty_project_count)
            .field("hidden_archived_count", &self.hidden_archived_count)
            .finish_non_exhaustive()
    }
}

pub struct PhoneModel {
    pub connection: ConnectionState,
    pub navigation: Navigation,
    pub snapshot: Arc<HostProjection>,
    pub closed_projects: BTreeSet<ProjectId>,
    pub closed_threads: BTreeSet<ThreadId>,
    pub expanded_rows: BTreeSet<u64>,
    pub list_options: ListOptions,
    pub thread_filter: ThreadFilter,
    pub threads_search_query: String,
    pub show_internal_archived: bool,
    pub theme_id: PhoneThemeId,
    pub theme_choice: ThemeChoice,
    threads_cache: OnceCell<ThreadsCache>,
    transcripts: BTreeMap<ThreadId, Transcript>,
    last_seqs: BTreeMap<ThreadId, u64>,
    oldest_seqs: BTreeMap<ThreadId, u64>,
    oldest_boundaries: BTreeMap<ThreadId, Boundary>,
    has_older: BTreeSet<ThreadId>,
    drafts: BTreeMap<ThreadId, String>,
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
            expanded_rows: BTreeSet::new(),
            list_options: ListOptions {
                order: ThreadOrder::Attention,
                hide_empty_projects: true,
                unread_first: true,
            },
            thread_filter: ThreadFilter::All,
            threads_search_query: String::new(),
            show_internal_archived: false,
            theme_id: PhoneThemeId::default(),
            theme_choice: ThemeChoice::default(),
            threads_cache: OnceCell::new(),
            transcripts: BTreeMap::new(),
            last_seqs: BTreeMap::new(),
            oldest_seqs: BTreeMap::new(),
            oldest_boundaries: BTreeMap::new(),
            has_older: BTreeSet::new(),
            drafts: BTreeMap::new(),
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

    pub fn invalidate_threads_cache(&mut self) {
        self.threads_cache.take();
    }

    pub fn apply_snapshot(&mut self, snapshot: Arc<HostProjection>) {
        self.snapshot = snapshot;
        self.invalidate_threads_cache();
    }

    #[must_use]
    pub fn threads_cache(&self) -> &ThreadsCache {
        self.threads_cache
            .get_or_init(|| self.build_threads_cache())
    }

    #[must_use]
    pub fn thread(&self, id: &ThreadId) -> Option<&Thread> {
        let index = *self.threads_cache().thread_index.get(id)?;
        self.snapshot.threads.get(index)
    }

    #[must_use]
    pub fn is_thread_ended(&self, id: &ThreadId) -> bool {
        self.thread(id)
            .is_some_and(|thread| thread.archived_at.is_none() && !thread.status.running())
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

    #[must_use]
    pub fn queued_for(&self, id: &ThreadId) -> &[QueuedMessage] {
        self.snapshot.queued.get(id).map_or(&[], Vec::as_slice)
    }

    #[must_use]
    pub fn is_thread_archived(&self, id: &ThreadId) -> bool {
        self.thread(id)
            .is_some_and(|thread| thread.archived_at.is_some())
    }

    #[must_use]
    pub fn is_thread_working(&self, id: &ThreadId) -> bool {
        let Some(thread) = self.thread(id) else {
            return false;
        };
        let busy = self
            .snapshot
            .thread_runtimes
            .get(id)
            .is_some_and(|state| state.busy);
        busy || matches!(
            thread.status,
            ThreadStatus::Starting | ThreadStatus::Stopping
        )
    }

    #[must_use]
    pub fn draft(&self, id: &ThreadId) -> &str {
        self.drafts.get(id).map_or("", String::as_str)
    }

    pub fn set_draft(&mut self, id: &ThreadId, text: String) {
        if text.is_empty() {
            self.drafts.remove(id);
        } else {
            self.drafts.insert(id.clone(), text);
        }
    }

    pub fn clear_draft(&mut self, id: &ThreadId) {
        self.drafts.remove(id);
    }

    pub fn clear_drafts(&mut self) {
        self.drafts.clear();
    }

    pub fn open_thread(&mut self, id: ThreadId) {
        let link = self.thread(&id).map_or(Link::Acp, |thread| thread.link);
        self.close_search();
        self.expanded_rows.clear();
        self.ctrl_active = false;
        self.navigation.push(Route::Thread {
            id,
            tab: ThreadTab::default_for(link),
        });
        self.invalidate_threads_cache();
    }

    pub fn toggle_row(&mut self, id: u64) {
        if !self.expanded_rows.remove(&id) {
            self.expanded_rows.insert(id);
        }
    }

    pub fn expand_row(&mut self, id: u64) {
        self.expanded_rows.insert(id);
    }

    #[must_use]
    pub fn is_row_expanded(&self, id: u64) -> bool {
        self.expanded_rows.contains(&id)
    }

    pub fn set_thread_filter(&mut self, filter: ThreadFilter) {
        self.thread_filter = filter;
        self.invalidate_threads_cache();
    }

    pub fn set_threads_search_query(&mut self, query: String) {
        self.threads_search_query = query;
        self.invalidate_threads_cache();
    }

    pub fn toggle_hide_empty_projects(&mut self) -> bool {
        self.list_options.hide_empty_projects = !self.list_options.hide_empty_projects;
        self.invalidate_threads_cache();
        self.list_options.hide_empty_projects
    }

    pub fn set_hide_empty_projects(&mut self, hide: bool) {
        self.list_options.hide_empty_projects = hide;
        self.invalidate_threads_cache();
    }

    pub fn toggle_internal_archived(&mut self) -> bool {
        self.show_internal_archived = !self.show_internal_archived;
        self.invalidate_threads_cache();
        self.show_internal_archived
    }

    #[must_use]
    pub fn empty_project_count(&self) -> usize {
        self.threads_cache().empty_project_count
    }

    #[must_use]
    pub fn hidden_archived_count(&self) -> usize {
        self.threads_cache().hidden_archived_count
    }

    #[must_use]
    pub fn project_thread_counts(&self) -> BTreeMap<ProjectId, usize> {
        self.threads_cache().project_counts.clone()
    }

    #[must_use]
    pub fn sorted_projects(&self) -> Vec<&Project> {
        let indicators = &self.threads_cache().indicators;
        let mut projects: Vec<&Project> = self.snapshot.projects.iter().collect();
        let stats = project_activity_stats(&self.snapshot.threads, indicators);
        projects.sort_by(|left, right| compare_projects(left, right, &stats));
        projects
    }

    #[must_use]
    pub fn needs_you_count(&self) -> usize {
        self.threads_cache().needs_you_count
    }

    pub fn go_back(&mut self) -> bool {
        if self.search_open {
            self.close_search();
            return true;
        }
        self.ctrl_active = false;
        let popped = self.navigation.pop();
        if popped {
            self.invalidate_threads_cache();
        }
        popped
    }

    pub fn toggle_project(&mut self, id: ProjectId) {
        if !self.closed_projects.remove(&id) {
            self.closed_projects.insert(id);
        }
        self.invalidate_threads_cache();
    }

    pub fn seed_events(&mut self, id: &ThreadId, events: &[Event]) {
        self.seed_events_page(id, events, None, None, false);
    }

    pub fn seed_events_page(
        &mut self,
        id: &ThreadId,
        events: &[Event],
        offered_options: Option<(u64, Vec<ThreadOption>)>,
        offered_commands: Option<(u64, Vec<ThreadCommand>)>,
        has_older: bool,
    ) {
        let transcript = self.transcripts.entry(id.clone()).or_default();
        transcript.fold_from(events);
        if let Some((seq, options)) = offered_options
            && transcript.options_seq.is_none_or(|seen| seq >= seen)
        {
            transcript.options = options;
            transcript.options_seq = Some(seq);
        }
        if let Some((seq, commands)) = offered_commands
            && transcript.commands_seq.is_none_or(|seen| seq >= seen)
        {
            transcript.commands = commands;
            transcript.commands_seq = Some(seq);
        }
        if let Some(first) = events.first() {
            self.oldest_seqs.insert(id.clone(), first.seq);
            if let Some(boundary) = Boundary::of(first) {
                self.oldest_boundaries.insert(id.clone(), boundary);
            } else {
                self.oldest_boundaries.remove(id);
            }
        } else {
            self.oldest_seqs.remove(id);
            self.oldest_boundaries.remove(id);
        }
        if let Some(last) = events.last() {
            self.last_seqs.insert(id.clone(), last.seq);
        }
        if has_older {
            self.has_older.insert(id.clone());
        } else {
            self.has_older.remove(id);
        }
        if self.active_thread_id() == Some(id) && self.search_open {
            self.recompute_search();
        }
    }

    pub fn prepend_older_events(
        &mut self,
        id: &ThreadId,
        events: &[Event],
        has_older: bool,
    ) -> usize {
        if has_older {
            self.has_older.insert(id.clone());
        } else {
            self.has_older.remove(id);
        }
        let Some(first) = events.first() else {
            return 0;
        };
        let boundary = self.oldest_boundaries.get(id).copied();
        let transcript = self.transcripts.entry(id.clone()).or_default();
        let added = transcript.prepend_older(events, boundary);
        self.oldest_seqs.insert(id.clone(), first.seq);
        if let Some(next_boundary) = Boundary::of(first) {
            self.oldest_boundaries.insert(id.clone(), next_boundary);
        } else {
            self.oldest_boundaries.remove(id);
        }
        if self.active_thread_id() == Some(id) && self.search_open {
            self.recompute_search();
        }
        added
    }

    #[must_use]
    pub fn oldest_seq(&self, id: &ThreadId) -> Option<u64> {
        self.oldest_seqs.get(id).copied()
    }

    #[must_use]
    pub fn has_older_events(&self, id: &ThreadId) -> bool {
        self.has_older.contains(id)
    }

    pub fn absorb_event(&mut self, id: &ThreadId, event: &Event) -> AbsorbResult {
        if self
            .last_seqs
            .get(id)
            .is_some_and(|seen| event.seq <= *seen)
        {
            return AbsorbResult::Duplicate;
        }
        self.last_seqs.insert(id.clone(), event.seq);
        let transcript = self.transcripts.entry(id.clone()).or_default();
        let dirty = match transcript.absorb(event) {
            Fold::Dirty(range) => Some(range),
            Fold::Ignored => None,
        };
        if self.active_thread_id() == Some(id) && self.search_open {
            self.recompute_search();
        }
        AbsorbResult::Applied { dirty }
    }

    #[must_use]
    pub fn visible_rows(&self) -> Vec<Row> {
        self.threads_cache().rows.clone()
    }

    fn build_threads_cache(&self) -> ThreadsCache {
        let indicators = self.compute_indicators();
        let thread_index: HashMap<ThreadId, usize> = self
            .snapshot
            .threads
            .iter()
            .enumerate()
            .map(|(index, thread)| (thread.id.clone(), index))
            .collect();
        let needle = fold_query(&self.threads_search_query);
        let project_counts = self.compute_project_counts(&indicators, &needle);
        let needs_you_count = self
            .snapshot
            .threads
            .iter()
            .filter(|thread| {
                thread.archived_at.is_none()
                    && thread.visibility == Visibility::Visible
                    && indicators.get(&thread.id) == Some(&ThreadIndicator::Needs)
            })
            .count();
        let active_projects: HashSet<&ProjectId> = self
            .snapshot
            .threads
            .iter()
            .filter(|thread| {
                thread.archived_at.is_none() && thread.visibility == Visibility::Visible
            })
            .map(|thread| &thread.project_id)
            .collect();
        let empty_project_count = self
            .snapshot
            .projects
            .iter()
            .filter(|project| !active_projects.contains(&project.id))
            .count();
        let hidden_archived_count = self
            .snapshot
            .threads
            .iter()
            .filter(|thread| thread.archived_at.is_some() && is_internal_worker(thread))
            .count();
        let rows = self.compute_visible_rows(&indicators, &needle);
        ThreadsCache {
            indicators,
            thread_index,
            rows,
            project_counts,
            needs_you_count,
            empty_project_count,
            hidden_archived_count,
        }
    }

    fn compute_project_counts(
        &self,
        indicators: &HashMap<ThreadId, ThreadIndicator>,
        needle: &str,
    ) -> BTreeMap<ProjectId, usize> {
        let project_matches: HashSet<&ProjectId> = self
            .snapshot
            .projects
            .iter()
            .filter(|project| !needle.is_empty() && matches_query(&project.name, needle))
            .map(|project| &project.id)
            .collect();
        let mut counts: BTreeMap<ProjectId, usize> = BTreeMap::new();
        for thread in &self.snapshot.threads {
            let included = match self.thread_filter {
                ThreadFilter::Archived => {
                    thread.archived_at.is_some()
                        && (self.show_internal_archived || !is_internal_worker(thread))
                }
                ThreadFilter::All => {
                    thread.archived_at.is_none() && thread.visibility == Visibility::Visible
                }
                ThreadFilter::NeedsYou => {
                    thread.archived_at.is_none()
                        && thread.visibility == Visibility::Visible
                        && indicators.get(&thread.id) == Some(&ThreadIndicator::Needs)
                }
                ThreadFilter::Working => {
                    thread.archived_at.is_none()
                        && thread.visibility == Visibility::Visible
                        && indicators.get(&thread.id) == Some(&ThreadIndicator::Working)
                }
            };
            if !included {
                continue;
            }
            if !needle.is_empty()
                && !project_matches.contains(&thread.project_id)
                && !matches_query(&thread.title, needle)
            {
                continue;
            }
            *counts.entry(thread.project_id.clone()).or_default() += 1;
        }
        counts
    }

    fn compute_visible_rows(
        &self,
        indicators: &HashMap<ThreadId, ThreadIndicator>,
        needle: &str,
    ) -> Vec<Row> {
        let shown_thread = self.active_thread_id();
        if self.thread_filter == ThreadFilter::Archived {
            let rows = self.archived_rows(indicators, shown_thread, !needle.is_empty());
            return filter_search_rows(rows, needle);
        }
        let mut listing = self.snapshot.sidebar();
        let stats = project_activity_stats(&listing.threads, indicators);
        listing
            .projects
            .sort_by(|left, right| compare_projects(left, right, &stats));
        let empty_closed = BTreeSet::new();
        let empty_closed_threads = BTreeSet::new();
        let (closed, closed_threads) = if needle.is_empty() {
            (&self.closed_projects, &self.closed_threads)
        } else {
            (&empty_closed, &empty_closed_threads)
        };
        let no_icon = |_: &str| None;
        let rows = sidebar_rows(
            &listing,
            &RowSource {
                chosen: None,
                closed,
                closed_threads,
                options: self.list_options,
                shown_thread,
                shown_project: None,
                indicator_source: indicators,
                custom_icon: &no_icon,
                suppress_selection: false,
            },
        );
        let filtered = match self.thread_filter {
            ThreadFilter::NeedsYou => filter_rows(rows, ThreadIndicator::Needs),
            ThreadFilter::Working => filter_rows(rows, ThreadIndicator::Working),
            ThreadFilter::All | ThreadFilter::Archived => rows,
        };
        filter_search_rows(filtered, needle)
    }

    fn archived_rows(
        &self,
        indicators: &HashMap<ThreadId, ThreadIndicator>,
        shown_thread: Option<&ThreadId>,
        force_open: bool,
    ) -> Vec<Row> {
        let suffixes = parent_suffixes(&self.snapshot.projects);
        let mut by_project: BTreeMap<&ProjectId, Vec<&Thread>> = BTreeMap::new();
        for thread in &self.snapshot.threads {
            if thread.archived_at.is_some()
                && (self.show_internal_archived || !is_internal_worker(thread))
            {
                by_project
                    .entry(&thread.project_id)
                    .or_default()
                    .push(thread);
            }
        }
        let mut projects: Vec<&Project> = self.snapshot.projects.iter().collect();
        projects.sort_by(|left, right| {
            let max_at = |id: &ProjectId| {
                by_project
                    .get(id)
                    .and_then(|list| list.iter().map(|t| t.latest_attention_at.0).max())
                    .unwrap_or(0)
            };
            max_at(&right.id)
                .cmp(&max_at(&left.id))
                .then_with(|| left.name.cmp(&right.name))
        });
        let mut rows = Vec::new();
        for project in projects {
            let Some(mut threads) = by_project.remove(&project.id) else {
                continue;
            };
            let open = force_open || !self.closed_projects.contains(&project.id);
            let suffix = suffixes.get(&project.id).cloned();
            let label = match &suffix {
                Some(suffix) => format!("{} · {suffix}", project.name),
                None => project.name.clone(),
            };
            rows.push(Row {
                kind: ListKind::Project {
                    id: project.id.clone(),
                    name: project.name.clone().into(),
                    path: project.path.clone(),
                    open,
                    kind: project.kind,
                },
                label: label.into(),
                detail: suffix.map(Into::into),
                selected: false,
                open: false,
            });
            if !open {
                continue;
            }
            sort_threads(&mut threads, self.list_options);
            for thread in threads {
                rows.push(Row {
                    kind: ListKind::Thread {
                        id: thread.id.clone(),
                        indicator: indicators
                            .get(&thread.id)
                            .copied()
                            .unwrap_or(ThreadIndicator::Ended),
                        pinned: thread.pinned,
                        muted: thread.notify == kg_domain::ThreadNotify::Muted,
                        depth: 0,
                        children: false,
                        expanded: true,
                        agent: kg_domain::agent_mark(&thread.provider),
                        link: thread.link,
                        provider: thread.provider.clone(),
                        custom_icon: None,
                    },
                    label: thread.title.clone().into(),
                    detail: None,
                    selected: shown_thread == Some(&thread.id),
                    open: false,
                });
            }
        }
        rows
    }

    #[must_use]
    pub fn indicators(&self) -> HashMap<ThreadId, ThreadIndicator> {
        self.threads_cache().indicators.clone()
    }

    fn compute_indicators(&self) -> HashMap<ThreadId, ThreadIndicator> {
        let pending = self.snapshot.pending();
        let pending_ids: HashSet<&ThreadId> = pending.iter().map(|item| &item.thread_id).collect();
        let mut map = HashMap::with_capacity(self.snapshot.threads.len());
        for thread in &self.snapshot.threads {
            let needs = pending_ids.contains(&thread.id);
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

    #[must_use]
    pub fn current_match_row_index(&self, id: &ThreadId) -> Option<(usize, Option<u64>)> {
        let matched = self.current_match()?;
        let transcript = self.transcripts.get(id)?;
        for (index, row) in transcript.rows.iter().enumerate() {
            if row.id == matched.row_id {
                return Some((index, None));
            }
            if row_contains_id(row, matched.row_id) {
                return Some((index, Some(row.id)));
            }
        }
        None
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

#[must_use]
pub fn is_internal_worker(thread: &Thread) -> bool {
    if thread.visibility == Visibility::Hidden {
        return true;
    }
    let lowered = thread.title.trim().to_ascii_lowercase();
    lowered == "auto name"
        || lowered.starts_with("auto name ")
        || lowered.starts_with("auto-name")
        || lowered.contains("auto name worker")
}

#[derive(Clone, Copy, Default)]
struct ProjectActivity {
    count: usize,
    priority: u8,
    latest_at: i64,
}

fn project_activity_stats(
    threads: &[Thread],
    indicators: &HashMap<ThreadId, ThreadIndicator>,
) -> HashMap<ProjectId, ProjectActivity> {
    let mut stats: HashMap<ProjectId, ProjectActivity> = HashMap::new();
    for thread in threads {
        if thread.archived_at.is_some() || thread.visibility != Visibility::Visible {
            continue;
        }
        let entry = stats.entry(thread.project_id.clone()).or_default();
        entry.count += 1;
        let rank = match indicators.get(&thread.id).copied() {
            Some(ThreadIndicator::Needs) => 3,
            Some(ThreadIndicator::Working | ThreadIndicator::Failed) => 2,
            Some(ThreadIndicator::Unread) => 1,
            _ => 0,
        };
        entry.priority = entry.priority.max(rank);
        entry.latest_at = entry
            .latest_at
            .max(thread.latest_attention_at.0.max(thread.updated_at.0));
    }
    stats
}

fn compare_projects(
    left: &Project,
    right: &Project,
    stats: &HashMap<ProjectId, ProjectActivity>,
) -> Ordering {
    let l = stats.get(&left.id).copied().unwrap_or_default();
    let r = stats.get(&right.id).copied().unwrap_or_default();
    let l_non_empty = l.count > 0;
    let r_non_empty = r.count > 0;
    r_non_empty
        .cmp(&l_non_empty)
        .then_with(|| r.priority.cmp(&l.priority))
        .then_with(|| r.latest_at.cmp(&l.latest_at))
        .then_with(|| left.sort.cmp(&right.sort))
        .then_with(|| left.name.cmp(&right.name))
        .then_with(|| left.id.0.cmp(&right.id.0))
}

fn matches_query(haystack: &str, folded_needle: &str) -> bool {
    fold_query(haystack).contains(folded_needle)
}

fn filter_rows(rows: Vec<Row>, target: ThreadIndicator) -> Vec<Row> {
    let mut out = Vec::new();
    let mut pending_project: Option<Row> = None;
    for row in rows {
        match &row.kind {
            ListKind::Project { .. } => {
                pending_project = Some(row);
            }
            ListKind::Thread { indicator, .. } if *indicator == target => {
                if let Some(project) = pending_project.take() {
                    out.push(project);
                }
                out.push(row);
            }
            ListKind::Thread { .. } => {}
        }
    }
    out
}

fn filter_search_rows(rows: Vec<Row>, needle: &str) -> Vec<Row> {
    if needle.is_empty() {
        return rows;
    }
    let mut out = Vec::new();
    let mut current_project: Option<(Row, bool)> = None;
    for row in rows {
        match &row.kind {
            ListKind::Project { name, .. } => {
                let matched = matches_query(name, needle) || matches_query(&row.label, needle);
                if matched {
                    out.push(row);
                    current_project = None;
                } else {
                    current_project = Some((row, false));
                }
            }
            ListKind::Thread { .. } => {
                if current_project.is_none() {
                    out.push(row);
                } else if matches_query(&row.label, needle) {
                    if let Some((project, emitted)) = current_project.as_mut()
                        && !*emitted
                    {
                        out.push(project.clone());
                        *emitted = true;
                    }
                    out.push(row);
                }
            }
        }
    }
    out
}

fn row_contains_id(row: &ChatRow, target: u64) -> bool {
    if row.id == target {
        return true;
    }
    match &row.kind {
        RowKind::Bundle(members) => members.iter().any(|member| row_contains_id(member, target)),
        RowKind::Turn(turn) => turn
            .members
            .iter()
            .any(|member| row_contains_id(member, target)),
        _ => false,
    }
}

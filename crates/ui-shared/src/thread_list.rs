use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use gpui::SharedString;
use kg_domain::{
    Project, ProjectId, ProjectKind, Sidebar, Thread, ThreadActivity, ThreadId, ThreadIndicator,
    newest_first,
};

pub mod view;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ThreadOrder {
    #[default]
    Current,
    Attention,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ListOptions {
    pub order: ThreadOrder,
    pub hide_empty_projects: bool,
    pub unread_first: bool,
}

impl ListOptions {
    #[must_use]
    pub fn from_saved(order: Option<&str>, hide_empty_projects: bool, unread_first: bool) -> Self {
        let order = if order == Some(kg_domain::prefs::SIDEBAR_ORDER_ATTENTION) {
            ThreadOrder::Attention
        } else {
            ThreadOrder::Current
        };
        Self {
            order,
            hide_empty_projects,
            unread_first,
        }
    }
}

pub fn sort_threads(threads: &mut [&Thread], options: ListOptions) {
    threads.sort_by(|left, right| {
        band(left, options)
            .cmp(&band(right, options))
            .then_with(|| match options.order {
                ThreadOrder::Current => newest_first(left, right),
                ThreadOrder::Attention => attention_first(left, right),
            })
    });
}

fn band(thread: &Thread, options: ListOptions) -> u8 {
    if thread.pinned {
        0
    } else if options.unread_first && thread.unread() {
        1
    } else {
        2
    }
}

fn attention_first(left: &Thread, right: &Thread) -> Ordering {
    right
        .latest_attention_at
        .cmp(&left.latest_attention_at)
        .then_with(|| right.id.cmp(&left.id))
}

#[derive(Clone)]
pub enum Kind {
    Project {
        id: ProjectId,
        name: SharedString,
        path: std::path::PathBuf,
        open: bool,
        kind: ProjectKind,
    },
    Thread {
        id: ThreadId,
        indicator: ThreadIndicator,
        pinned: bool,
        muted: bool,
        depth: u16,
        children: bool,
        expanded: bool,
        agent: Option<(&'static str, &'static str)>,
        link: kg_domain::Link,
        provider: String,
        custom_icon: Option<Arc<[u8]>>,
    },
}

#[derive(Clone)]
pub struct Row {
    pub kind: Kind,
    pub label: SharedString,
    pub detail: Option<SharedString>,
    pub selected: bool,
    pub open: bool,
}

pub struct RowSource<'a> {
    pub chosen: Option<&'a ProjectId>,
    pub closed: &'a BTreeSet<ProjectId>,
    pub closed_threads: &'a BTreeSet<ThreadId>,
    pub options: ListOptions,
    pub shown_thread: Option<&'a ThreadId>,
    pub shown_project: Option<&'a ProjectId>,
    pub indicator_source: &'a HashMap<ThreadId, ThreadIndicator>,
    pub custom_icon: &'a dyn Fn(&str) -> Option<Arc<[u8]>>,
    pub suppress_selection: bool,
}

pub fn sidebar_rows(listing: &Sidebar, source: &RowSource<'_>) -> Vec<Row> {
    let suffixes = parent_suffixes(&listing.projects);
    let mut by_project: BTreeMap<&ProjectId, Vec<&Thread>> = BTreeMap::new();
    for thread in &listing.threads {
        if thread.archived_at.is_none() {
            by_project
                .entry(&thread.project_id)
                .or_default()
                .push(thread);
        }
    }
    let mut rows = Vec::new();
    for project in &listing.projects {
        let mut threads = by_project.remove(&project.id).unwrap_or_default();
        let kept = source.chosen == Some(&project.id) || source.shown_project == Some(&project.id);
        if threads.is_empty() && source.options.hide_empty_projects && !kept {
            continue;
        }
        let open = !source.closed.contains(&project.id);
        let suffix = suffixes.get(&project.id).cloned();
        let label = match &suffix {
            Some(suffix) => format!("{} · {suffix}", project.name),
            None => project.name.clone(),
        };
        rows.push(Row {
            kind: Kind::Project {
                id: project.id.clone(),
                name: project.name.clone().into(),
                path: project.path.clone(),
                open,
                kind: project.kind,
            },
            label: label.into(),
            detail: suffix.map(SharedString::from),
            selected: project_selected(source, &project.id),
            open: false,
        });
        if !open {
            continue;
        }
        sort_threads(&mut threads, source.options);
        append_threads(&mut rows, &threads, source);
    }
    rows
}

fn append_threads(rows: &mut Vec<Row>, threads: &[&Thread], source: &RowSource<'_>) {
    let ids: BTreeSet<_> = threads.iter().map(|thread| &thread.id).collect();
    let mut children: BTreeMap<&ThreadId, Vec<&Thread>> = BTreeMap::new();
    for &thread in threads {
        if let Some(parent) = &thread.parent_thread_id {
            children.entry(parent).or_default().push(thread);
        }
    }
    let roots = threads.iter().filter(|thread| {
        thread
            .parent_thread_id
            .as_ref()
            .is_none_or(|parent| !ids.contains(parent))
    });
    let mut visited = BTreeSet::new();
    for thread in roots.chain(threads) {
        append_thread(rows, thread, &children, &mut visited, 0, source);
    }
}

fn append_thread(
    rows: &mut Vec<Row>,
    thread: &Thread,
    children_of: &BTreeMap<&ThreadId, Vec<&Thread>>,
    visited: &mut BTreeSet<ThreadId>,
    depth: u16,
    source: &RowSource<'_>,
) {
    if !visited.insert(thread.id.clone()) {
        return;
    }
    let children = children_of.contains_key(&thread.id);
    let expanded = !source.closed_threads.contains(&thread.id);
    let custom_icon = (source.custom_icon)(&thread.provider);
    rows.push(Row {
        kind: Kind::Thread {
            id: thread.id.clone(),
            indicator: source
                .indicator_source
                .get(&thread.id)
                .copied()
                .unwrap_or_else(|| ThreadIndicator::of(thread, ThreadActivity::default())),
            pinned: thread.pinned,
            muted: thread.notify == kg_domain::ThreadNotify::Muted,
            depth,
            children,
            expanded,
            agent: kg_domain::agent_mark(&thread.provider),
            link: thread.link,
            provider: thread.provider.clone(),
            custom_icon,
        },
        label: thread.title.clone().into(),
        detail: None,
        selected: source.shown_thread == Some(&thread.id),
        open: false,
    });
    for &child in children_of.get(&thread.id).into_iter().flatten() {
        if expanded {
            append_thread(rows, child, children_of, visited, depth + 1, source);
        } else {
            mark_descendants(child, children_of, visited);
        }
    }
}

fn mark_descendants(
    thread: &Thread,
    children_of: &BTreeMap<&ThreadId, Vec<&Thread>>,
    visited: &mut BTreeSet<ThreadId>,
) {
    if !visited.insert(thread.id.clone()) {
        return;
    }
    for &child in children_of.get(&thread.id).into_iter().flatten() {
        mark_descendants(child, children_of, visited);
    }
}

fn project_selected(source: &RowSource<'_>, id: &ProjectId) -> bool {
    if source.suppress_selection || source.shown_thread.is_some() {
        return false;
    }
    source.chosen == Some(id)
}

pub fn parent_suffixes(projects: &[Project]) -> BTreeMap<ProjectId, String> {
    let mut groups: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (index, project) in projects.iter().enumerate() {
        groups.entry(project.name.as_str()).or_default().push(index);
    }
    let mut suffixes = BTreeMap::new();
    for indexes in groups.values() {
        if indexes.len() < 2 {
            continue;
        }
        let parents: Vec<Vec<String>> = indexes
            .iter()
            .map(|index| parent_parts(&projects[*index].path))
            .collect();
        let longest = parents.iter().map(Vec::len).max().unwrap_or(0);
        let Some(length) = (1..=longest).find(|length| {
            let mut seen = BTreeSet::new();
            parents.iter().all(|parts| {
                let suffix = suffix_of(parts, *length);
                !suffix.is_empty() && seen.insert(suffix)
            })
        }) else {
            continue;
        };
        for (index, parts) in indexes.iter().zip(parents) {
            suffixes.insert(projects[*index].id.clone(), suffix_of(&parts, length));
        }
    }
    suffixes
}

#[must_use]
pub fn project_name(
    projects: &[Project],
    suffixes: &BTreeMap<ProjectId, String>,
    id: &ProjectId,
) -> String {
    let Some(project) = projects.iter().find(|project| &project.id == id) else {
        return id.0.clone();
    };
    match suffixes.get(id) {
        Some(suffix) => format!("{} · {suffix}", project.name),
        None => project.name.clone(),
    }
}

fn parent_parts(path: &Path) -> Vec<String> {
    let mut parts: Vec<String> = path
        .components()
        .filter_map(|component| match component {
            std::path::Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            std::path::Component::Prefix(_)
            | std::path::Component::RootDir
            | std::path::Component::CurDir
            | std::path::Component::ParentDir => None,
        })
        .collect();
    parts.pop();
    parts
}

fn suffix_of(parts: &[String], length: usize) -> String {
    if length == 0 || parts.len() < length {
        return String::new();
    }
    parts[parts.len() - length..].join("/")
}

#[cfg(test)]
#[path = "thread_list_test.rs"]
mod tests;

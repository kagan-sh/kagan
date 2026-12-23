use crate::kagan::sidebar::{
    names::parent_suffixes,
    options,
    state::{Kind, Row, Shows, Sidebar},
};
use gpui::{App, SharedString};
use kg_domain::{ProjectId, Thread, ThreadActivity, ThreadId, ThreadIndicator};
use std::collections::{BTreeMap, BTreeSet, HashMap};

struct Scope<'a> {
    sidebar: &'a Sidebar,
    client: crate::HostClient,
    indicators: HashMap<ThreadId, ThreadIndicator>,
    cx: &'a App,
    shown: Option<ThreadId>,
}

pub(super) fn sidebar_rows(sidebar: &Sidebar, shows: &Shows, cx: &App) -> Vec<Row> {
    let listing = &sidebar.listing;
    let suffixes = parent_suffixes(&listing.projects);
    let on_screen = if shows.page.is_some() || shows.pages.archived {
        None
    } else {
        shows.thread.clone()
    };
    let client = crate::HostClient::global(cx);
    let indicators = client.thread_indicators(cx);
    let scope = Scope {
        sidebar,
        client,
        indicators,
        cx,
        shown: on_screen,
    };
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
        let kept =
            sidebar.chosen() == Some(&project.id) || shows.project.as_ref() == Some(&project.id);
        if threads.is_empty() && sidebar.options.hide_empty_projects && !kept {
            continue;
        }
        let open = !sidebar.closed.contains(&project.id);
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
            selected: project_selected(sidebar, shows, &project.id),
            open: false,
        });
        if !open {
            continue;
        }
        options::sort_threads(&mut threads, sidebar.options);
        append_threads(&mut rows, &threads, &scope);
    }
    rows
}

fn append_threads(rows: &mut Vec<Row>, threads: &[&Thread], scope: &Scope) {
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
    // Threads whose parents form a loop have no root, so every thread is offered after the roots.
    for thread in roots.chain(threads) {
        append_thread(rows, thread, &children, &mut visited, 0, scope);
    }
}

fn append_thread(
    rows: &mut Vec<Row>,
    thread: &Thread,
    children_of: &BTreeMap<&ThreadId, Vec<&Thread>>,
    visited: &mut BTreeSet<ThreadId>,
    depth: u16,
    scope: &Scope,
) {
    if !visited.insert(thread.id.clone()) {
        return;
    }
    let children = children_of.contains_key(&thread.id);
    let expanded = !scope.sidebar.closed_threads.contains(&thread.id);
    let custom_icon = scope.client.saved_icon_for_line(&thread.provider, scope.cx);
    rows.push(Row {
        kind: Kind::Thread {
            id: thread.id.clone(),
            indicator: scope
                .indicators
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
        selected: scope.shown.as_ref() == Some(&thread.id),
        open: false,
    });
    for &child in children_of.get(&thread.id).into_iter().flatten() {
        if expanded {
            append_thread(rows, child, children_of, visited, depth + 1, scope);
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

fn project_selected(sidebar: &Sidebar, shows: &Shows, id: &ProjectId) -> bool {
    if shows.page.is_some() || shows.pages.archived || shows.thread.is_some() {
        return false;
    }
    sidebar.chosen() == Some(id)
}

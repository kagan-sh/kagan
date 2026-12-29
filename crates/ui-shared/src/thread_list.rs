use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use gpui::SharedString;
use kg_domain::{
    Project, ProjectId, ProjectKind, Sidebar, Thread, ThreadActivity, ThreadId, ThreadIndicator,
    newest_first,
};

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
mod tests {
    use super::*;
    use kg_domain::{Link, Project, ProjectKind, ThreadStatus, Timestamp, Visibility};

    fn project(id: &str, name: &str, path: &str) -> Project {
        Project {
            id: ProjectId(id.into()),
            kind: ProjectKind::Standard,
            name: name.into(),
            path: std::path::PathBuf::from(path),
            git_remote_url: None,
            sort: 0,
            program: None,
        }
    }

    fn thread(id: &str, project: &str, created: i64) -> Thread {
        Thread {
            id: ThreadId(id.into()),
            project_id: ProjectId(project.into()),
            environment_id: None,
            title: id.into(),
            title_locked: false,
            provider: "sh".into(),
            link: Link::Terminal,
            status: ThreadStatus::Idle,
            visibility: Visibility::Visible,
            parent_thread_id: None,
            quiet: false,
            notify: kg_domain::ThreadNotify::Default,
            lifecycle_owner_thread_id: None,
            section_id: None,
            pinned: false,
            last_read_at: Some(Timestamp(created)),
            latest_attention_at: Timestamp(created),
            mark: kg_domain::ThreadMark::None,
            archived_at: None,
            created_at: Timestamp(created),
            updated_at: Timestamp(created),
        }
    }

    #[test]
    fn list_options_read_the_saved_order_and_flags() {
        let attention =
            ListOptions::from_saved(Some(kg_domain::prefs::SIDEBAR_ORDER_ATTENTION), true, true);
        assert_eq!(attention.order, ThreadOrder::Attention);
        assert!(attention.hide_empty_projects);
        assert!(attention.unread_first);
        let current = ListOptions::from_saved(None, false, false);
        assert_eq!(current.order, ThreadOrder::Current);
        assert!(!current.hide_empty_projects);
        assert!(!current.unread_first);
    }

    #[test]
    fn pinned_then_unread_then_newest_orders_a_list() {
        let mut newest = thread("thr_new", "prj", 5);
        newest.last_read_at = Some(Timestamp(5));
        let mut unread = thread("thr_unread", "prj", 1);
        unread.last_read_at = Some(Timestamp(0));
        let pinned = {
            let mut thread = thread("thr_pinned", "prj", 2);
            thread.pinned = true;
            thread
        };
        let old = thread("thr_old", "prj", 2);
        let mut threads = vec![&old, &newest, &unread, &pinned];
        sort_threads(
            &mut threads,
            ListOptions {
                order: ThreadOrder::Current,
                hide_empty_projects: false,
                unread_first: true,
            },
        );
        let ids: Vec<_> = threads.iter().map(|thread| thread.id.0.as_str()).collect();
        assert_eq!(ids, ["thr_pinned", "thr_unread", "thr_new", "thr_old"]);
    }

    #[test]
    fn attention_order_compares_attention_timestamps() {
        let mut early = thread("thr_early", "prj", 1);
        early.latest_attention_at = Timestamp(10);
        let mut late = thread("thr_late", "prj", 1);
        late.latest_attention_at = Timestamp(20);
        let mut threads = vec![&early, &late];
        sort_threads(
            &mut threads,
            ListOptions {
                order: ThreadOrder::Attention,
                hide_empty_projects: false,
                unread_first: false,
            },
        );
        assert_eq!(threads[0].id.0, "thr_late");
    }

    #[test]
    fn sidebar_rows_nest_children_and_hide_empty_projects() {
        let projects = vec![
            project("prj_full", "Full", "/work/full"),
            project("prj_empty", "Empty", "/work/empty"),
        ];
        let parent = thread("thr_parent", "prj_full", 2);
        let mut child = thread("thr_child", "prj_full", 1);
        child.parent_thread_id = Some(parent.id.clone());
        let listing = Sidebar {
            projects,
            sections: Vec::new(),
            threads: vec![parent, child],
        };
        let closed = BTreeSet::new();
        let closed_threads = BTreeSet::new();
        let indicators = HashMap::new();
        let options = ListOptions {
            order: ThreadOrder::Current,
            hide_empty_projects: true,
            unread_first: false,
        };
        let source = RowSource {
            chosen: None,
            closed: &closed,
            closed_threads: &closed_threads,
            options,
            shown_thread: None,
            shown_project: None,
            indicator_source: &indicators,
            custom_icon: &|_| None,
            suppress_selection: false,
        };
        let rows = sidebar_rows(&listing, &source);
        let kinds: Vec<_> = rows
            .iter()
            .map(|row| match &row.kind {
                Kind::Project { id, .. } => format!("project:{}", id.0),
                Kind::Thread { id, depth, .. } => format!("thread:{}:{}", id.0, depth),
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "project:prj_full",
                "thread:thr_parent:0",
                "thread:thr_child:1",
            ]
        );

        let mut with_closed_child = BTreeSet::new();
        with_closed_child.insert(ThreadId("thr_parent".into()));
        let collapsed = RowSource {
            closed_threads: &with_closed_child,
            ..source
        };
        let rows = sidebar_rows(&listing, &collapsed);
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn project_suffixes_name_colliding_projects() {
        let projects = vec![
            project("prj_a", "Work", "/Users/me/alpha/work"),
            project("prj_b", "Work", "/Users/me/beta/work"),
            project("prj_c", "Solo", "/tmp/solo"),
        ];
        let suffixes = parent_suffixes(&projects);
        assert_eq!(
            suffixes.get(&ProjectId("prj_a".into())).map(String::as_str),
            Some("alpha")
        );
        assert_eq!(
            suffixes.get(&ProjectId("prj_b".into())).map(String::as_str),
            Some("beta")
        );
        assert!(!suffixes.contains_key(&ProjectId("prj_c".into())));
        assert_eq!(
            project_name(&projects, &suffixes, &ProjectId("prj_a".into())),
            "Work · alpha"
        );
        assert_eq!(
            project_name(&projects, &suffixes, &ProjectId("missing".into())),
            "missing"
        );
    }
}

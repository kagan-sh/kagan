use super::*;
use kg_domain::Link as KGLink;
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

#[test]
fn a_thread_seal_prefers_the_saved_icon_over_chat_and_terminal() {
    use super::view::seal_glyph;
    use crate::design::Glyph as SealGlyph;
    let icon: std::sync::Arc<[u8]> = std::sync::Arc::from("<svg></svg>".as_bytes());
    assert!(matches!(
        seal_glyph(None, KGLink::Acp, Some(icon.clone())),
        SealGlyph::Custom(_)
    ));
    assert!(matches!(
        seal_glyph(None, KGLink::Acp, None),
        SealGlyph::Chat
    ));
    assert!(matches!(
        seal_glyph(None, KGLink::Terminal, None),
        SealGlyph::Terminal
    ));
    assert!(matches!(
        seal_glyph(
            Some(("claude", "agents/claude.svg")),
            KGLink::Acp,
            Some(icon)
        ),
        SealGlyph::Agent(_)
    ));
}

#[test]
fn every_indicator_maps_to_its_status_tone() {
    use super::view::indicator_tone;
    use crate::theme::Tone;
    use kg_domain::ThreadIndicator;
    for (indicator, tone) in [
        (ThreadIndicator::Needs, Tone::Needs),
        (ThreadIndicator::Failed, Tone::Failed),
        (ThreadIndicator::Working, Tone::Busy),
        (ThreadIndicator::Ended, Tone::Ended),
        (ThreadIndicator::Unread, Tone::Done),
        (ThreadIndicator::Idle, Tone::Idle),
    ] {
        assert_eq!(indicator_tone(indicator), tone);
    }
}

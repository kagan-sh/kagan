use std::path::Path;

use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, TestAppContext};
use kg_domain::{Link, ProjectId, Thread, ThreadId, ThreadStatus, Timestamp, Visibility};

use crate::tests::kagan::{focused_of, host_then, open, present, role_of, run_shell, shows};
use crate::tests::sidebar::layout::focus_row;

/// The threads a test seeds straight into the store, past the many a window can show at once.
const MANY: usize = 300;

fn thread(index: usize) -> Thread {
    let at = i64::try_from(index).expect("a small count");
    Thread {
        id: ThreadId(format!("thr_many_{index:03}")),
        project_id: ProjectId("prj_kagan".into()),
        environment_id: None,
        title: format!("Many {index:03}"),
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
        last_read_at: None,
        latest_attention_at: Timestamp(0),
        mark: kg_domain::ThreadMark::None,
        archived_at: None,
        created_at: Timestamp(at),
        updated_at: Timestamp(at),
    }
}

fn seed_many(dir: &Path, count: usize) {
    let store = kg_store::Store::open(dir.join("kagan.sqlite3")).unwrap();
    for index in 0..count {
        store.put_thread(&thread(index)).unwrap();
    }
}

fn row(index: usize) -> String {
    format!("thread-thr_many_{index:03}")
}

/// The rows a frame drew, as the indices of the seeded threads it reports.
fn drawn(cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<usize> {
    (0..MANY)
        .filter(|index| present(cx, window, &row(*index)))
        .collect()
}

/// The element path a name sits on, the tree `kg ui snapshot` prints.
fn path(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) -> Vec<String> {
    let ids = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
                .map(|element| element.path)
        })
        .unwrap()
        .unwrap_or_else(|| panic!("{name} is not drawn"));
    ids.into_iter()
        .filter_map(|id| match id {
            ElementId::Name(name) => Some(name.to_string()),
            _ => None,
        })
        .collect()
}

#[gpui_kit::test]
fn a_long_list_draws_only_the_rows_the_window_shows(cx: &mut TestAppContext) {
    let _data = host_then(cx, |dir| seed_many(dir, MANY));
    let task = cx.update(crate::kagan::open);
    let _kagan = cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
    let window = cx.update(|cx| cx.windows()[0]);

    let first = drawn(cx, window);
    assert!(!first.is_empty(), "the list drew no row at all");
    assert!(
        first.len() < 60,
        "the list drew {} of {MANY} rows",
        first.len()
    );
    assert!(
        !present(cx, window, &row(0)),
        "the oldest row is off screen but drawn"
    );

    // The keyboard walks past the frame's window, and the list follows it: the row it lands on is
    // drawn, and the first window's rows are gone. The list is newest first, so 40 keys below the
    // newest row is 40 indices older.
    focus_row(cx, window, &row(MANY - 1));
    for _ in 0..40 {
        cx.simulate_keystrokes(window, "down");
        cx.run_until_parked();
    }
    let landed = MANY - 1 - 40;
    assert_eq!(
        focused_of(cx, window, &row(landed)),
        Some(true),
        "the keyboard did not walk to {}",
        row(landed)
    );
    assert!(
        !first.contains(&landed),
        "{} was in the first window, so the list never scrolled",
        row(landed)
    );
    assert!(
        shows(cx, window, &row(landed)),
        "the focused row is not drawn"
    );
    assert!(
        !present(cx, window, &row(MANY - 1)),
        "the list kept the row it scrolled away from"
    );
}

#[gpui_kit::test]
fn the_threads_are_a_list_and_the_foot_has_its_own_toolbar(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    assert!(present(cx, window, &format!("thread-{id}")));
    assert_eq!(
        role_of(cx, window, "sidebar-threads"),
        Some(gpui_kit::Role::List)
    );
    assert_eq!(
        role_of(cx, window, "sidebar-nav-landmark"),
        Some(gpui_kit::Role::Toolbar)
    );
    let nav = path(cx, window, "automations-door");
    assert!(
        nav.iter().any(|id| id == "sidebar-nav-landmark"),
        "the automations door is not in the toolbar: {nav:?}"
    );
    assert!(
        !nav.iter().any(|id| id == "sidebar-threads"),
        "the automations door is still inside the thread list: {nav:?}"
    );
    let threads = path(cx, window, &format!("thread-{id}"));
    assert!(
        threads.iter().any(|id| id == "sidebar-threads"),
        "the row is outside the thread list: {threads:?}"
    );
}

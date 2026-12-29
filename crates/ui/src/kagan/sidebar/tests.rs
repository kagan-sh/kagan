use std::path::PathBuf;

use gpui::AppContext as _;
use kg_domain::{ProjectId, ProjectKind};

use crate::kagan::sidebar::state::{Kind, Row};
use kg_ui_shared::thread_list::view::row_tip;

fn project(kind: ProjectKind) -> Row {
    Row {
        kind: Kind::Project {
            id: ProjectId("personal".into()),
            name: "Personal".into(),
            path: PathBuf::new(),
            open: true,
            kind,
        },
        label: "Personal".into(),
        detail: None,
        selected: false,
        open: true,
    }
}

#[gpui::test]
fn row_focus_prunes_stale_rows_and_keeps_the_rails_and_tail(cx: &mut gpui::TestAppContext) {
    let (kagan, window, _data) = crate::tests::kagan::open(cx);
    let kept = crate::tests::kagan::run_shell(cx);
    let archived = crate::tests::kagan::run_shell(cx);
    let sidebar = cx.update(|cx| kagan.read(cx).sidebar.clone());
    cx.update(|cx| {
        sidebar.update(cx, |sidebar, cx| {
            sidebar
                .row_focus
                .insert("surface-item-dev.test.rail-tool".into(), cx.focus_handle());
        });
    });
    let archived_row = format!("thread-{}", archived.0);
    let kept_row = format!("thread-{}", kept.0);
    assert!(cx.update(|cx| sidebar.read(cx).row_focus.contains_key(&archived_row)));
    let archive = cx.update(|cx| {
        kg_core::Workspace::dispatch(
            kg_domain::Op::Thread(kg_domain::ThreadOp::Archive {
                id: archived.clone(),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(archive).unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        let sidebar = sidebar.read(cx);
        assert!(
            !sidebar.row_focus.contains_key(&archived_row),
            "the archived row kept its focus handle"
        );
        assert!(sidebar.row_focus.contains_key(&kept_row));
        for id in [
            "add-project",
            "plugins-door",
            "surface-item-dev.test.rail-tool",
        ] {
            assert!(
                sidebar.row_focus.contains_key(id),
                "{id} was dropped from the row focus map"
            );
        }
    });
}

#[test]
fn the_personal_header_says_what_it_holds() {
    assert_eq!(
        row_tip(&project(ProjectKind::Personal)).as_ref(),
        "Threads that are not in a project. Each one gets its own folder."
    );
    // A standard project keeps its whole name in the tooltip, path and all.
    assert_eq!(
        row_tip(&project(ProjectKind::Standard)).as_ref(),
        "Personal"
    );
}

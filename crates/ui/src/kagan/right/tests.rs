#![expect(
    clippy::disallowed_methods,
    reason = "temporary W0-B allowlist: UI filesystem and process call sites are cleaned up in W5"
)]
use super::*;
use crate::kagan::right::state::Panel;
use gpui::{AppContext as _, TestAppContext};

#[gpui::test]
fn pruning_parked_panels_keeps_only_live_threads(cx: &mut TestAppContext) {
    let mut sidebar = cx.update(Sidebar::new);
    let live = ThreadId("live".into());
    let gone = ThreadId("gone".into());
    sidebar.parked.insert(Some(live.clone()), Panel::default());
    sidebar.parked.insert(Some(gone), Panel::default());
    sidebar.parked.insert(None, Panel::default());
    sidebar.prune([&live]);
    assert_eq!(
        sidebar.parked.keys().cloned().collect::<Vec<_>>(),
        vec![None, Some(live)]
    );
}

#[gpui::test]
fn every_tab_variant_has_a_registered_header_focus(cx: &mut TestAppContext) {
    let (kagan, _window, _data) = crate::tests::kagan::open(cx);
    cx.update(|cx| {
        let handle = cx.focus_handle();
        let tabs = [
            Tab::Questions,
            Tab::Changes,
            Tab::Details,
            Tab::Browser,
            Tab::Terminal(1),
            Tab::Preview,
            Tab::Plugin("panel-dev.kagan.one-board".into()),
        ];
        kagan.update(cx, |kagan, _| {
            for tab in &tabs {
                kagan
                    .right
                    .headers
                    .insert(tab.id().into_owned(), handle.clone());
            }
            for tab in &tabs {
                assert_eq!(tab.header(kagan), Some(handle.clone()));
            }
        });
    });
}

#[gpui::test]
fn overflow_tabs_need_a_shown_thread(cx: &mut TestAppContext) {
    let (kagan, _window, _data) = crate::tests::kagan::open_empty(cx);
    let titles = cx.update(|cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.tabs.browser = true;
            kagan
                .right_tab_titles(cx)
                .into_iter()
                .map(|(tab, _)| tab)
                .collect::<Vec<_>>()
        })
    });
    assert!(!titles.contains(&Tab::Browser));
}

#[gpui::test]
fn section_focus_lands_on_the_selected_preview_header(cx: &mut TestAppContext) {
    let (kagan, window, data) = crate::tests::kagan::open(cx);
    let id = crate::tests::kagan::run_shell(cx);
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.select(id.clone(), window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    std::fs::write(data.path().join("notes.txt"), "one\n").unwrap();
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.show_preview(Some(id.clone()), "notes.txt".into(), window, cx);
        });
    })
    .unwrap();
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    assert!(
        kagan.read_with(cx, |kagan, _| kagan
            .right
            .tab_focus(&Tab::Preview)
            .is_some()),
        "the preview tab registers a header focus"
    );
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            crate::kagan::right::tab::focus_right_panel(kagan, window, cx);
        });
    })
    .unwrap();
    let held = cx
        .update_window(window, |_, window, cx| {
            kagan.read_with(cx, |kagan, _| kagan.right.header_holds_focus(window, cx))
        })
        .unwrap();
    assert!(held, "section focus fell back to the panel door");
}

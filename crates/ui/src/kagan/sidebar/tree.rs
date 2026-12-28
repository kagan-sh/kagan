use crate::kagan::sidebar::state::{Row, Shows, Sidebar};
use gpui::App;
use kg_domain::{ThreadId, ThreadIndicator};
use std::collections::HashMap;

pub(super) fn sidebar_rows(sidebar: &Sidebar, shows: &Shows, cx: &App) -> Vec<Row> {
    let client = crate::HostClient::global(cx);
    let indicators: HashMap<ThreadId, ThreadIndicator> = client.thread_indicators(cx);
    let on_screen = if shows.page.is_some() || shows.pages.archived {
        None
    } else {
        shows.thread.as_ref()
    };
    let source = kg_ui_shared::thread_list::RowSource {
        chosen: sidebar.chosen(),
        closed: &sidebar.closed,
        closed_threads: &sidebar.closed_threads,
        options: sidebar.options,
        shown_thread: on_screen,
        shown_project: shows.project.as_ref(),
        indicator_source: &indicators,
        custom_icon: &|provider: &str| client.saved_icon_for_line(provider, cx),
        suppress_selection: shows.page.is_some() || shows.pages.archived,
    };
    kg_ui_shared::thread_list::sidebar_rows(&sidebar.listing, &source)
}

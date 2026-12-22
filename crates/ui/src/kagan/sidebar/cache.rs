use crate::kagan::sidebar::state::{
    HeightsKey, Kind, Layout, Row, RowCache, Shows, ShowsKey, Sidebar,
};
use crate::kagan::sidebar::tree::sidebar_rows;
use std::rc::Rc;

use gpui::{App, SharedString, Window};
use kg_core::Workspace;

use crate::theme::{SpaceStep, control_height, space};

impl ShowsKey {
    fn of(sidebar: &Sidebar, shows: &Shows) -> Self {
        Self {
            thread: shows.thread.clone(),
            project: shows.project.clone(),
            chosen: sidebar.chosen().cloned(),
            hides_thread: shows.page.is_some() || shows.pages.archived,
        }
    }
}

impl HeightsKey {
    fn of(cx: &App) -> Self {
        Self {
            gap: space(SpaceStep::Sm, cx).to_bits(),
            project: control_height(cx).to_bits(),
            thread: crate::kagan::layout::presets::thread_row_height(cx).to_bits(),
        }
    }
}

pub(super) fn rows_and_layout(
    sidebar: &mut Sidebar,
    shows: &Shows,
    window: &mut Window,
    cx: &mut App,
) -> Rc<Vec<Row>> {
    let key = ShowsKey::of(sidebar, shows);
    let heights = HeightsKey::of(cx);
    if let Some(cache) = sidebar.cache.as_mut()
        && cache.shows == key
        && cache.heights == heights
    {
        let rows: &mut Vec<Row> = Rc::make_mut(&mut cache.rows);
        refresh_indicators(rows, cx);
        return Rc::clone(&cache.rows);
    }
    let rows = Rc::new(sidebar_rows(sidebar, shows, cx));
    sidebar.layout = Layout::new(&rows, cx);
    let missing: Vec<String> = sidebar
        .layout
        .ids()
        .filter(|id| !sidebar.row_focus.contains_key(*id))
        .map(str::to_owned)
        .collect();
    for id in missing {
        let focus = crate::design::tab_stop(window, cx, SharedString::from(id.as_str()));
        sidebar.row_focus.insert(id, focus);
    }
    sidebar.cache = Some(RowCache {
        shows: key,
        heights,
        rows: Rc::clone(&rows),
    });
    rows
}

fn refresh_indicators(rows: &mut [Row], cx: &App) {
    let workspace = Workspace::global(cx);
    let workspace = workspace.read(cx);
    let asked = workspace.asked_threads();
    for row in rows {
        if let Kind::Thread { id, indicator, .. } = &mut row.kind
            && let Some(entity) = workspace.thread(id)
        {
            let record = entity.read(cx).record();
            *indicator = workspace.thread_indicator_with(record, asked.contains(id), cx);
        }
    }
}

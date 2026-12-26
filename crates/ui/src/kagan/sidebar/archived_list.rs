use crate::HostClient;
use crate::kagan::Kagan;
use crate::kagan::archived::{RowControls, archived_empty, retired_row};
use crate::kagan::sidebar::parent_suffixes;
use crate::theme::{SpaceStep, control_height, fixed, row_height, space};
use gpui::{
    AnyElement, App, Context, FocusHandle, IntoElement, ParentElement as _, Styled as _, Window,
    div, point, px,
};
use kg_core::WorkspaceSnapshot;
use kg_domain::{EnvironmentId, EnvironmentProvider, ProjectId, Thread, ThreadId};
use kg_kit::component::v_flex;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

struct CachedRow {
    index: usize,
    top: f32,
    height: f32,
    base: usize,
    removal: Option<(EnvironmentId, String)>,
}

struct Filtered {
    query: String,
    row_height: u32,
    listed_len: usize,
    generation: u64,
    rows: Vec<CachedRow>,
    stops: Vec<FocusHandle>,
    stop_rows: Vec<usize>,
    total: f32,
}

thread_local! {
    static FILTERED: RefCell<Option<(gpui::EntityId, Filtered)>> = const { RefCell::new(None) };
    static HANDLES: RefCell<Option<(gpui::EntityId, HashMap<String, FocusHandle>)>> =
        const { RefCell::new(None) };
}

fn handle(id: gpui::EntityId, name: &str, cx: &mut Context<Kagan>) -> FocusHandle {
    HANDLES.with(|handles| {
        let mut handles = handles.borrow_mut();
        if handles.as_ref().is_none_or(|(seen, _)| *seen != id) {
            *handles = Some((id, HashMap::new()));
        }
        let Some((_, map)) = handles.as_mut() else {
            return cx.focus_handle().tab_stop(true);
        };
        map.entry(name.to_owned())
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    })
}

struct VisibleRow {
    index: usize,
    top: f32,
    height: f32,
    base: usize,
    removal: Option<(EnvironmentId, String)>,
}

fn build_filtered(
    id: gpui::EntityId,
    query: &str,
    threads: &[Thread],
    snapshot: &WorkspaceSnapshot,
    cx: &mut Context<Kagan>,
) -> Filtered {
    let row = row_height(cx);
    let mut indices = Vec::new();
    for (index, thread) in threads.iter().enumerate() {
        if query.is_empty() || thread.title.to_lowercase().contains(query) {
            indices.push(index);
        }
    }
    let failed: HashMap<EnvironmentId, String> = failed_removals(snapshot)
        .into_iter()
        .map(|(id, message)| (id.clone(), message.to_owned()))
        .collect();
    let mut first_for_env: HashMap<EnvironmentId, usize> = HashMap::new();
    let extra = space(SpaceStep::Xs, cx) * 2. + control_height(cx) + 16.;
    let mut rows = Vec::with_capacity(indices.len());
    let mut stops = Vec::new();
    let mut stop_rows = Vec::new();
    let mut total = 0.;
    for (position, &index) in indices.iter().enumerate() {
        if position > 0 {
            total += fixed::GAP_TIGHT;
        }
        let thread = &threads[index];
        let removal = thread.environment_id.as_ref().and_then(|environment| {
            let message = failed.get(environment)?;
            let first = if let Some(first) = first_for_env.get(environment) {
                *first == position
            } else {
                first_for_env.insert(environment.clone(), position);
                true
            };
            first.then(|| (environment.clone(), message.clone()))
        });
        let height = row + if removal.is_some() { extra } else { 0. };
        rows.push(CachedRow {
            index,
            top: total,
            height,
            base: 0,
            removal,
        });
        total += height;
    }
    let mut active = HashSet::new();
    for (position, row) in rows.iter_mut().enumerate() {
        row.base = stops.len();
        let thread = &threads[row.index];
        let mut names = vec![
            format!("archived-row-{}", thread.id),
            format!("archived-restore-{}", thread.id),
            format!("archived-thread-delete-{}", thread.id),
        ];
        if let Some((environment, _)) = &row.removal {
            names.push(format!("retry-removal-{environment}"));
        }
        for name in names {
            stops.push(handle(id, &name, cx));
            stop_rows.push(position);
            active.insert(name);
        }
    }
    HANDLES.with(|handles| {
        let mut handles = handles.borrow_mut();
        if let Some((seen, map)) = handles.as_mut()
            && *seen == id
        {
            map.retain(|name, _| active.contains(name));
        }
    });
    Filtered {
        query: query.to_owned(),
        row_height: row.to_bits(),
        listed_len: threads.len(),
        generation: snapshot.generation,
        rows,
        stops,
        stop_rows,
        total,
    }
}

fn ensure_filtered(
    kagan: &Kagan,
    query: &str,
    threads: &[Thread],
    cx: &mut Context<Kagan>,
) -> bool {
    let id = kagan.archived.entity_id();
    let row = row_height(cx).to_bits();
    let snapshot = HostClient::global(cx).snapshot(cx);
    let generation = snapshot.generation;
    let fresh = FILTERED.with(|cache| {
        cache.borrow().as_ref().is_some_and(|(seen, filtered)| {
            *seen == id
                && filtered.query == query
                && filtered.row_height == row
                && filtered.listed_len == threads.len()
                && filtered.generation == generation
        })
    });
    if !fresh {
        let filtered = build_filtered(id, query, threads, &snapshot, cx);
        let empty = filtered.rows.is_empty();
        FILTERED.with(|cache| *cache.borrow_mut() = Some((id, filtered)));
        return empty;
    }
    FILTERED.with(|cache| {
        cache
            .borrow()
            .as_ref()
            .is_some_and(|(_, filtered)| filtered.rows.is_empty())
    })
}

fn visible_rows(kagan: &Kagan, window: &Window, cx: &App) -> Option<(Vec<VisibleRow>, f32)> {
    let id = kagan.archived.entity_id();
    let page = kagan.archived.read(cx);
    let scrolled = -f32::from(page.scroll.offset().y);
    let viewport = f32::from(page.scroll.bounds().size.height);
    let viewport = if viewport > 0. {
        viewport
    } else {
        f32::from(window.viewport_size().height)
    };
    let row = row_height(cx);
    let overscan = (row + fixed::GAP_TIGHT) * 3.;
    let lower = scrolled - overscan;
    let upper = scrolled + viewport + (row + fixed::GAP_TIGHT) * 25.;
    FILTERED.with(|cache| {
        let cache = cache.borrow();
        let (seen, filtered) = cache.as_ref()?;
        if *seen != id {
            return None;
        }
        let start = filtered
            .rows
            .partition_point(|row| row.top + row.height < lower);
        let end = filtered.rows.partition_point(|row| row.top < upper);
        let mut visible = Vec::with_capacity(end.saturating_sub(start));
        for row in filtered
            .rows
            .iter()
            .take(end.min(filtered.rows.len()))
            .skip(start)
        {
            visible.push(VisibleRow {
                index: row.index,
                top: row.top,
                height: row.height,
                base: row.base,
                removal: row.removal.clone(),
            });
        }
        Some((visible, filtered.total))
    })
}

fn project_names(kagan: &Kagan, cx: &App) -> HashMap<ProjectId, String> {
    let sidebar = kagan.sidebar.read(cx);
    let suffixes = parent_suffixes(&sidebar.listing.projects);
    sidebar
        .listing
        .projects
        .iter()
        .map(|project| {
            let name = match suffixes.get(&project.id) {
                Some(suffix) => format!("{} · {suffix}", project.name),
                None => project.name.clone(),
            };
            (project.id.clone(), name)
        })
        .collect()
}

fn render_rows(
    threads: &[Thread],
    visible: Vec<VisibleRow>,
    total: f32,
    names: &HashMap<ProjectId, String>,
    shown: Option<&ThreadId>,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let mut lines: Vec<AnyElement> = Vec::new();
    let mut cursor = 0.;
    for VisibleRow {
        index,
        top,
        height,
        base,
        removal,
    } in visible
    {
        if top > cursor {
            lines.push(div().h(px(top - cursor)).flex_shrink_0().into_any_element());
        }
        let thread = &threads[index];
        let project = names
            .get(&thread.project_id)
            .cloned()
            .unwrap_or_else(|| thread.project_id.0.clone());
        let (row, restore, delete, retry) = FILTERED.with(|cache| {
            let cache = cache.borrow();
            let Some((_, filtered)) = cache.as_ref() else {
                return (
                    cx.focus_handle(),
                    cx.focus_handle(),
                    cx.focus_handle(),
                    None,
                );
            };
            let at = |offset: usize| filtered.stops.get(base + offset).cloned();
            (
                at(0).unwrap_or_else(|| cx.focus_handle()),
                at(1).unwrap_or_else(|| cx.focus_handle()),
                at(2).unwrap_or_else(|| cx.focus_handle()),
                removal.as_ref().and_then(|_| at(3)),
            )
        });
        lines.push(
            retired_row(
                thread,
                project,
                shown == Some(&thread.id),
                RowControls {
                    row,
                    restore,
                    delete,
                    retry,
                },
                removal,
                cx,
            )
            .into_any_element(),
        );
        cursor = top + height;
    }
    if total > cursor {
        lines.push(
            div()
                .h(px(total - cursor))
                .flex_shrink_0()
                .into_any_element(),
        );
    }
    v_flex().children(lines).into_any_element()
}

pub(in crate::kagan) fn body(
    kagan: &Kagan,
    query: &str,
    listed: Option<&[Thread]>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let Some(threads) = listed else {
        clear_cache();
        return div().into_any_element();
    };
    if threads.is_empty() {
        clear_cache();
        return archived_empty(
            "No archived threads.",
            "Archive a thread from its menu; Restore brings it back.",
            kg_kit::icons::IconName::Archive,
        )
        .0;
    }
    if ensure_filtered(kagan, query, threads, cx) {
        return archived_empty(
            "No archived threads match.",
            "Clear the search to see them all.",
            kg_kit::icons::IconName::Search,
        )
        .0;
    }
    let Some((visible, total)) = visible_rows(kagan, window, cx) else {
        return div().into_any_element();
    };
    let shown = kagan.shown_thread(cx);
    let names = project_names(kagan, cx);
    render_rows(threads, visible, total, &names, shown.as_ref(), cx)
}

fn failed_removals(snapshot: &WorkspaceSnapshot) -> HashMap<&EnvironmentId, &str> {
    snapshot
        .environments
        .iter()
        .filter(|environment| environment.provider == EnvironmentProvider::Worktree)
        .filter_map(|environment| {
            environment
                .error
                .as_deref()
                .map(|error| (&environment.id, error))
        })
        .collect()
}

fn clear_cache() {
    FILTERED.with(|cache| *cache.borrow_mut() = None);
    HANDLES.with(|handles| *handles.borrow_mut() = None);
}

pub(in crate::kagan) fn stops(kagan: &Kagan) -> Vec<FocusHandle> {
    let id = kagan.archived.entity_id();
    FILTERED.with(|cache| {
        cache
            .borrow()
            .as_ref()
            .filter(|(seen, _)| *seen == id)
            .map_or_else(Vec::new, |(_, filtered)| filtered.stops.clone())
    })
}

pub(in crate::kagan) fn reveal(
    kagan: &Kagan,
    focus: &FocusHandle,
    window: &Window,
    cx: &App,
) -> bool {
    let Some((top, height)) = FILTERED.with(|cache| {
        let cache = cache.borrow();
        let (seen, filtered) = cache.as_ref()?;
        if *seen != kagan.archived.entity_id() {
            return None;
        }
        let stop = filtered.stops.iter().position(|handle| handle == focus)?;
        let row = *filtered.stop_rows.get(stop)?;
        let entry = filtered.rows.get(row)?;
        Some((entry.top, entry.height))
    }) else {
        return false;
    };
    let page = kagan.archived.read(cx);
    let scroll = &page.scroll;
    let viewport = f32::from(scroll.bounds().size.height);
    let viewport = if viewport > 0. {
        viewport
    } else {
        f32::from(window.viewport_size().height)
    };
    let margin = space(SpaceStep::Sm, cx);
    let current = -f32::from(scroll.offset().y);
    let top = top - margin;
    let bottom = top + height + margin * 2.;
    let y = if top < current {
        top
    } else if bottom > current + viewport {
        bottom - viewport
    } else {
        current
    };
    scroll.set_offset(point(px(0.), px(-y.max(0.))));
    true
}

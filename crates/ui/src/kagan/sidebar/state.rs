use crate::kagan::shown::state::ThreadPick;
use crate::kagan::usage::state::Usage;
use crate::kagan::{
    sidebar::{options::ListOptions, order::Place},
    surface::state::OpenSurface,
};
use gpui::WeakEntity;
use gpui::{Entity, FocusHandle, ScrollHandle, SharedString, Subscription, actions};
use kg_domain::{PluginId, ProjectId, ProjectKind, ThreadId, ThreadIndicator};
use kg_kit::component::Icon;
use kg_kit::component::menu::PopupMenu;
use std::rc::Rc;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

pub(in crate::kagan) const PLUGINS_DOOR: &str = "plugins-door";

pub(in crate::kagan) const THREAD_ROW: &str = "thread-";

pub(in crate::kagan) const PROJECT_ROW: &str = "project-";

pub(in crate::kagan) fn thread_row(id: &ThreadId) -> String {
    format!("{THREAD_ROW}{id}")
}

actions!(
    sidebar,
    [
        ActivateRow,
        EnterRow,
        FocusPreviousRow,
        FocusNextRow,
        Collapse,
        Expand,
        Threads,
        ManagePlugins
    ]
);

pub(in crate::kagan) enum Event {
    Thread(ThreadId),
    Project(ProjectId),
    Start(ProjectId),
    ThreadActions(ThreadId),
    MoveThread(ThreadId),
    RemoveProject(ProjectId, crate::kagan::PersonAction),
    AgentRules(ProjectId),
    Reorder {
        id: ProjectId,
        before: Option<ProjectId>,
    },
    RowPick(ThreadId, ThreadPick),
    OpenSurface(OpenSurface),
    ClosePage,
    Threads,
    ManagePlugins,
    Settings,
    Archived,
    Automations,
}

#[derive(Default, Clone, Copy)]
pub(in crate::kagan) struct Pages {
    pub(in crate::kagan) archived: bool,
    pub(in crate::kagan) skills: bool,
    pub(in crate::kagan) automations: bool,
}

// What the window shows, read for each frame. A door opened between frames keeps the frame's
// copy, so its rows know what is already open.
#[derive(Clone)]
pub(in crate::kagan) struct Shows {
    pub(in crate::kagan) thread: Option<ThreadId>,
    pub(in crate::kagan) page: Option<(PluginId, String)>,
    pub(in crate::kagan) project: Option<ProjectId>,
    pub(in crate::kagan) tool: Option<PluginId>,
    pub(in crate::kagan) pages: Pages,
    pub(in crate::kagan) in_settings: bool,
}

pub(in crate::kagan) struct Sidebar {
    pub(in crate::kagan) listing: kg_domain::Sidebar,
    // Archived threads the list's tail offers, and where they are.
    pub(super) archived: usize,
    // The frame's shown state, so a door opened between frames builds its rows from it.
    pub(super) shown: Option<Shows>,
    // The open plugins shelf, and the width the foot last measured.
    pub(super) shelf: Option<Entity<Shelf>>,
    pub(super) room: Option<gpui::Pixels>,
    pub(super) chosen: Option<ProjectId>,
    // Projects whose threads are hidden. Kept on this window only, and not saved.
    pub(super) closed: BTreeSet<ProjectId>,
    pub(super) closed_threads: BTreeSet<ThreadId>,
    pub(super) focus: FocusHandle,
    pub(super) thread_scroll: ScrollHandle,
    pub(super) scroll_thread: Option<String>,
    // The left tool row to focus after its body closes, when that row is still shown.
    pub(super) return_tool: Option<String>,
    // The rows of the last frame in draw order, with where each one sits. Arrow keys follow this
    // list, so it matches the rows on screen even when the frame drew only some of them.
    pub(super) layout: Layout,
    pub(super) cache: Option<RowCache>,
    pub(super) indicators_dirty: bool,
    // The list's tail rows (Archived, Add project). They sit under the scrolling list, not in it,
    // so the arrow keys take them after the last row without moving the scroll.
    pub(super) tail_order: Vec<String>,
    pub(super) row_focus: BTreeMap<String, FocusHandle>,
    pub(super) row_menu: Option<(Entity<PopupMenu>, Subscription, ThreadId)>,
    pub(super) options: ListOptions,
    pub(in crate::kagan) hidden_rail: BTreeSet<PluginId>,
    pub(super) list_focus: FocusHandle,
    // The strip's door back to the list. It outlives the list's drawing, so a hidden list can hand
    // the keyboard to it.
    pub(super) show_list_focus: FocusHandle,
    pub(super) list_menu: Option<(Entity<PopupMenu>, Subscription)>,
    pub(super) drag: Option<ProjectId>,
    pub(super) drop: Option<(ProjectId, Place)>,
    pub(super) drag_keys: Option<Subscription>,
    pub(in crate::kagan) usage: Entity<Usage>,
}

#[derive(Clone)]
pub(super) enum Kind {
    Project {
        id: ProjectId,
        name: SharedString,
        path: PathBuf,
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
        custom_icon: Option<std::sync::Arc<[u8]>>,
    },
}

#[derive(Clone)]
pub(super) struct Row {
    pub(super) kind: Kind,
    pub(super) label: SharedString,
    pub(super) detail: Option<SharedString>,
    pub(super) selected: bool,
    pub(super) open: bool,
}

#[derive(PartialEq, Eq)]
pub(super) struct ShowsKey {
    pub(super) thread: Option<ThreadId>,
    pub(super) project: Option<ProjectId>,
    pub(super) chosen: Option<ProjectId>,
    pub(super) hides_thread: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct HeightsKey {
    pub(super) gap: u32,
    pub(super) project: u32,
    pub(super) thread: u32,
}

pub(super) struct RowCache {
    pub(super) shows: ShowsKey,
    pub(super) heights: HeightsKey,
    pub(super) rows: Rc<Vec<Row>>,
}

#[derive(Clone, Copy)]
pub(super) struct Span {
    pub(super) top: f32,
    pub(super) gap: f32,
    pub(super) height: f32,
}

// The rows a frame laid out, in draw order, and where each one sits. Held by the sidebar between
// frames: the keyboard, the reveal and the needs banner read rows the frame did not draw.
#[derive(Default)]
pub(super) struct Layout {
    pub(super) rows: Vec<(String, Span)>,
    pub(super) total: f32,
}

#[derive(Clone)]
pub(super) enum Mark {
    Icon(Box<Icon>),
    Letter(SharedString),
}

#[derive(Clone)]
pub(super) enum Opens {
    ManagePlugins,
    Surface { open: OpenSurface, page: bool },
}

#[derive(Clone)]
pub(super) struct Door {
    pub(super) id: SharedString,
    pub(super) title: SharedString,
    pub(super) mark: Mark,
    // `Tool` or `Page` on plugin doors, or None on the manage row.
    pub(super) kind: Option<&'static str>,
    pub(super) opens: Opens,
    pub(super) selected: bool,
    pub(super) plugin: Option<PluginId>,
    pub(super) hint: SharedString,
    // Built once with the row; the value a reader hears does not change while it is open.
    pub(super) value: Option<SharedString>,
}

pub(super) struct Shelf {
    // The shelf's rows; the manage row is its footer, one more row in the cursor's list.
    pub(super) doors: Vec<Door>,
    pub(super) footer: Option<Door>,
    pub(super) cursor: usize,
    pub(super) width: f32,
    pub(super) focus: FocusHandle,
    pub(super) scroll: ScrollHandle,
    pub(super) sidebar: WeakEntity<Sidebar>,
    pub(super) hide: Option<(Entity<PopupMenu>, Subscription)>,
}

pub(in crate::kagan) fn surface_event(page: bool, selected: bool, open: &OpenSurface) -> Event {
    match (selected, page) {
        (false, _) => Event::OpenSurface(open.clone()),
        (true, true) => Event::ClosePage,
        (true, false) => Event::Threads,
    }
}

#[derive(Clone)]
pub(super) enum Fold {
    Project(ProjectId),
    Thread(ThreadId),
}

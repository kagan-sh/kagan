use crate::kagan::activity::state::Strip;
use crate::kagan::archived::state::Page;
#[cfg(feature = "desktop")]
use crate::kagan::browser::state::{Browser, LinkMenu};
use crate::kagan::changes::state::Changes;
use crate::kagan::commands::state::CommandList;
#[cfg(feature = "desktop")]
use crate::kagan::plugin_actions::state::Plugins;
use crate::kagan::screen::state::Screen;
use crate::kagan::settings::state::{Prefs, SettingsState};
use crate::kagan::shown::state::TitleState;
use crate::kagan::start::state::StartState;
use crate::kagan::surface::state::SlotState;
use crate::kagan::tabs::state::Tabs;
use crate::kagan::toast::state::{Toast, Toasts};
use layout::Layout;
pub(crate) mod actions;
mod activity;
#[cfg(test)]
pub(crate) use activity::Part as ActivityPart;
mod archive_prompt;
mod archived;
mod ask_card;
mod ask_form;
pub(crate) mod attention;
mod automations;
#[cfg(feature = "desktop")]
pub(crate) mod browser;
pub(crate) mod changes;
pub(crate) mod chat;
pub(crate) mod commands;
mod controls;
mod details;
pub(crate) mod dispatch;
#[cfg(target_os = "macos")]
mod dock;
pub(crate) mod header;
mod keys;
mod layout;
pub(crate) mod menus;
mod navigation;
mod needs;
mod notify;
mod person;
#[cfg(all(test, unix))]
pub(crate) use notify::notice_decisions;
#[cfg(feature = "desktop")]
mod approval_strip;
pub(crate) mod parent;
pub(crate) mod picker;
mod place;
#[cfg(feature = "desktop")]
mod plugin_actions;
pub(super) mod preview;
mod project_picker;
mod question;
pub(crate) mod quit;
mod remote;
mod review;
mod right;
mod rules;
mod screen;
pub(crate) mod search;
mod settings;
mod setup_guide;
mod shell;
mod shown;
mod sidebar;
mod skills;
mod start;
mod surface;
mod tabs;
mod throttle;
mod update;
mod variables;
#[cfg(feature = "desktop")]
pub(crate) mod web_panel;
#[cfg(feature = "desktop")]
pub(crate) use web_panel::drop_plugin as drop_web_panel;

mod events;
mod files;
mod focus_ring;
mod font;
mod host;
mod render;
mod startup;
#[cfg(test)]
mod tests;
mod threads;
pub(crate) use crate::kagan::thread_key::ThreadKey;
#[cfg(test)]
pub(crate) use tests::*;
mod toast;

#[cfg(feature = "desktop")]
pub(crate) use crate::kagan::chord::bind;
#[cfg(feature = "desktop")]
pub(crate) use crate::kagan::host_key::page_host_key;
pub(crate) use keys::install_keys;
#[cfg(feature = "desktop")]
pub(crate) use surface::Commit as SurfaceCommit;
#[cfg(feature = "desktop")]
pub(crate) use surface::paint_then_settle;
#[cfg(feature = "desktop")]
pub(crate) use surface::warm_surface;
pub(crate) use update::WhatsNew;
mod chord;
#[cfg(feature = "desktop")]
mod host_key;
mod main_window;
mod thread_key;
mod window;

pub(crate) use crate::kagan::main_window::front;
pub(crate) use crate::kagan::main_window::shows;
#[cfg(feature = "desktop")]
pub(crate) use crate::kagan::main_window::{show_preview, with_front};
pub(crate) use window::{
    kagan_windows, show, show_automations, show_plugin_settings, show_project_settings,
    show_settings, show_skills, start_plugin, start_skill, watch_waiting,
};

use std::collections::BTreeSet;

use crate::kagan::chat::view::ChatView;
use crate::ui_observe::FrameBounds;
use gpui::{AnyWindowHandle, Entity, FocusHandle, SharedString, Subscription, Task};
use kg_kit::component::resizable::ResizableState;

use kg_domain::{PendingInteractionId, ProjectId, Thread, ThreadId};

pub(super) use crate::design::geometry::shell::MIN_HEIGHT;

struct OpenChat {
    id: ThreadId,
    view: Entity<ChatView>,
    _requests: Subscription,
}

pub(crate) struct Kagan {
    screen: Screen,
    pub(in crate::kagan) frame: FrameBounds,
    terminal_font_size: u8,
    terminal_font_epoch: u64,
    window_title: String,
    sidebar: Entity<crate::kagan::sidebar::state::Sidebar>,
    picker: Entity<picker::Picker>,
    start: StartState,
    questions: Entity<attention::Attention>,
    note: Option<SharedString>,
    // A prompt the program did not take, with the thread it belongs to, for the person to copy.
    prompt_notice: Option<(ThreadId, String)>,
    chats: Vec<OpenChat>,
    focus: FocusHandle,
    center_focus: FocusHandle,
    // The shown terminal header's first Tab stop, so F6 (which cannot make a keyed state outside a
    // frame) can land on it.
    header_first: Option<FocusHandle>,
    // The header's own focus path, so F6 reads a focused header control as the page.
    header_group: FocusHandle,
    surface_close_focus: FocusHandle,
    slots: SlotState,
    typing: bool,
    quiet: Task<()>,
    on_screen: BTreeSet<PendingInteractionId>,
    announced: BTreeSet<PendingInteractionId>,
    typed_watch: Option<Subscription>,
    changes: Changes,
    details: Entity<details::Details>,
    tabs: Tabs,
    review_drafts: review::Drafts,
    agent_annotations: review::AgentAnnotations,
    #[cfg(feature = "desktop")]
    plugins: Plugins,
    right: crate::kagan::right::state::Sidebar,
    layout: Layout,
    viewport: gpui::Pixels,
    prefs: Entity<Prefs>,
    panes: layout::Panes,
    left_overlay_focus: FocusHandle,
    start_on_load: Option<ProjectId>,
    settings: SettingsState,
    settling: bool,
    columns: Entity<ResizableState>,
    window: AnyWindowHandle,
    title: TitleState,
    open_thread: Option<Thread>,
    archived: Entity<Page>,
    #[cfg(feature = "desktop")]
    browser: Browser,
    #[cfg(feature = "desktop")]
    panel_snapshots:
        std::collections::HashMap<(kg_domain::PluginId, String), kg_domain::BrowserSnapshot>,
    #[cfg(feature = "desktop")]
    link_menu: Option<LinkMenu>,
    _subscriptions: Vec<Subscription>,
    setup_replay: bool,
    agent_scan: Option<Task<()>>,
    toasts: Toasts,
    activity: Strip,
    commands: Option<CommandList>,
    // The first frame focuses this named row, once the sidebar or rail has drawn it.
    focus_row_on_paint: Option<String>,
    // The list row that opened Settings, so closing it puts the keyboard back there.
    return_row: Option<String>,
    // The frame that first draws an opened right panel gives its selected tab the keyboard.
    focus_panel_on_paint: Option<()>,
    // The frame that first draws a new approval gives its card the keyboard, on the safe answer.
    focus_card_on_paint: Option<String>,
    focus_walk: Option<FocusWalk>,
}

// The three sections the section key walks, left to right.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FocusWalk {
    Sidebar,
    Terminal,
    Panels,
}

impl FocusWalk {
    fn next(self) -> Self {
        match self {
            Self::Sidebar => Self::Terminal,
            Self::Terminal => Self::Panels,
            Self::Panels => Self::Sidebar,
        }
    }
}

pub(crate) use person::PersonAction;
#[cfg(any(test, feature = "test"))]
pub(crate) use person::test_person_action;

#[cfg(feature = "test")]
impl Kagan {
    pub(crate) fn testing_grid(&self, cx: &gpui::App) -> Option<kg_domain::Grid> {
        match self.screen.shown() {
            screen::state::Shown::Thread(view) => Some(view.read(cx).grid().clone()),
            screen::state::Shown::Chat(_)
            | screen::state::Shown::Nothing
            | screen::state::Shown::Start(_) => None,
        }
    }
}

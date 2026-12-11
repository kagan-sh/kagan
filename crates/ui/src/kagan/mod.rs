use changes::Changes;
use layout::Layout;
use plugin_actions::Plugins;
mod activity;
#[cfg(test)]
pub(crate) use activity::Part as ActivityPart;
mod archive_prompt;
mod archived;
mod ask_card;
mod ask_form;
pub(crate) mod attention;
mod automations;
pub(crate) mod browser;
pub(crate) mod changes;
pub(crate) mod chat;
pub(crate) mod commands;
mod controls;
mod design;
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
mod overlays;
pub(crate) mod picker;
mod place;
mod plugin_actions;
mod preview;
mod question;
pub(crate) mod quit;
mod replace;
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
mod update;
mod usage;
mod variables;
pub(crate) mod web_panel;
pub(crate) use web_panel::drop_plugin as drop_web_panel;

mod events;
mod files;
mod font;
mod host;
mod render;
mod startup;
#[cfg(test)]
mod tests;
mod threads;
#[cfg(test)]
pub(crate) use tests::*;
mod toast;
use toast::Toast;

pub(crate) use keys::bind;
pub(crate) use keys::install_keys;
pub(crate) use surface::Commit as SurfaceCommit;
pub(crate) use surface::paint_then_settle;
mod window;

pub(crate) use window::shows;
pub(crate) use window::{
    front, kagan_windows, show, show_automations, show_design, show_plugin_settings, show_preview,
    show_project_settings, show_settings, show_skills, start_plugin, start_skill, watch_waiting,
    with_front,
};

use std::collections::{BTreeMap, BTreeSet};

use crate::terminal::TerminalView;

use chat::ChatView;
use gpui_kit::component::input::InputState;
use gpui_kit::component::resizable::ResizableState;
use gpui_kit::{
    AnyWindowHandle, App, ElementId, Entity, FocusHandle, ScrollHandle, SharedString, Subscription,
    Task, Window, actions,
};

use kg_domain::{PendingInteractionId, ProjectId, Thread, ThreadId};

pub(crate) const TITLE: &str = "Kagan";
const MIN_HEIGHT: f32 = 360.;
pub(crate) const CONTEXT: &str = kg_plugins::keys::WINDOW_CONTEXT;

pub(crate) use controls::text_width;

pub(crate) fn tab_stop(
    window: &mut Window,
    cx: &mut App,
    key: impl Into<ElementId>,
) -> FocusHandle {
    window
        .use_keyed_state(key, cx, |_, cx| cx.focus_handle().tab_stop(true))
        .read(cx)
        .clone()
}

actions!(
    kagan,
    [
        NewThread,
        StopThread,
        CancelTurn,
        SendChat,
        ArchiveThread,
        TogglePinned,
        StartAgain,
        SaveDiagnostics,
        CopyThreadId,
        AddProject,
        FocusSidebar,
        FocusNextSection,
        FocusPreviousSection,
        RestoreThread,
        ToggleSidebar,
        ToggleRightSidebar,
        ToggleActivityLog,
        CloseActivityLog,
        DismissRightOverlay,
        DismissLeftOverlay,
        OpenSettings,
        OpenSkills,
        OpenAutomations,
        OpenUsage,
        UseProjectFolder,
        UseWorktreeFolder,
        UseTerminalLink,
        UseChatLink,
        RetryBranches,
        RetryPrograms,
        ToggleStartFold,
        StartNextField,
        StartPreviousField,
        SelectCard,
        ToggleCustomCommand,
        CloseCustomCommand,
        PinSavedProgram,
        RenameSavedProgram,
        DeleteSavedProgram,
        SaveSavedProgram,
        ThreadActions,
        RenameThread,
        MoveThread,
        Bigger,
        Smaller,
        ActualSize,
        NewTheme,
        OpenThemes,
        Preview,
        FocusLatestToast,
        DismissToast
    ]
);

#[derive(Clone)]
enum Shown {
    Nothing,
    Start(ProjectId),
    Thread(Entity<TerminalView>),
    Chat(Entity<ChatView>),
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one panel's own one-frame state"
)]
pub(crate) struct Kagan {
    screen: screen::Screen,
    terminal_font_size: u8,
    terminal_font_epoch: u64,
    window_title: String,
    sidebar: Entity<sidebar::Sidebar>,
    picker: Entity<picker::Picker>,
    start: start::StartState,
    questions: Entity<attention::Attention>,
    _questions_watch: Subscription,
    note: Option<SharedString>,
    // A prompt the program did not take, with the thread it belongs to, for the person to copy.
    prompt_notice: Option<(ThreadId, String)>,
    // The chats this window opened, so a thread shown again keeps its folded transcript.
    chats: BTreeMap<ThreadId, Entity<ChatView>>,
    focus: FocusHandle,
    center_focus: FocusHandle,
    // The shown terminal header's first Tab stop, so F6 (which cannot make a keyed state outside a
    // frame) can land on it.
    header_first: Option<FocusHandle>,
    // The header's own focus path, so F6 reads a focused header control as the page.
    header_group: FocusHandle,
    surface_close_focus: FocusHandle,
    archive_close_focus: FocusHandle,
    // The note's Delete archived… is the page's one other button, and part of its ring.
    archive_delete_focus: FocusHandle,
    slots: surface::SlotState,
    typing: bool,
    quiet: Task<()>,
    on_screen: BTreeSet<PendingInteractionId>,
    announced: BTreeSet<PendingInteractionId>,
    typed_watch: Option<Subscription>,
    changes: Changes,
    details: details::Details,
    tabs: tabs::Tabs,
    review_drafts: review::Drafts,
    plugins: Plugins,
    right: right::Sidebar,
    layout: Layout,
    viewport: gpui_kit::Pixels,
    prefs: Entity<settings::Prefs>,
    _settings_watch: [Subscription; 3],
    panes: layout::Panes,
    left_overlay_focus: FocusHandle,
    start_on_load: Option<ProjectId>,
    settings: settings::SettingsState,
    settling: bool,
    columns: Entity<ResizableState>,
    window: AnyWindowHandle,
    title: shown::TitleState,
    open_thread: Option<Thread>,
    retired_load: Task<()>,
    archive_query: Entity<InputState>,
    // The rows the page drew last, so Tab walks the ring of controls that are on screen.
    archive_rows: Vec<FocusHandle>,
    // The list's scroll, so a row Tab lands on below the fold is brought into view.
    archive_scroll: ScrollHandle,
    // The first frame with archived rows moves the keyboard from Close into the search.
    archive_focus: bool,
    archive_was_empty: bool,
    archive_deleting: bool,
    _archive_watch: Subscription,
    browser: browser::Browser,
    _subscriptions: [Subscription; 5],
    _sidebar_watch: [Subscription; 2],
    _appearance: Subscription,
    _theme_paint: Subscription,
    _theme_notice: Subscription,
    setup_replay: bool,
    agent_scan: Option<Task<()>>,
    toasts: toast::Toasts,
    activity: activity::Strip,
    _update_watch: Subscription,
    _pending_watch: Subscription,
    _release: Subscription,
    _poll: Task<()>,
    commands: Option<commands::CommandList>,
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

use crate::kagan::actions::{
    About, ActualSize, AddProject, ArchiveThread, Bigger, Close, Docs, Hide, HideOthers, Minimize,
    NewThread, OpenSettings, Quit, RenameThread, ShowAll, Smaller, StartAgain, StopThread,
    ToggleActivityLog, ToggleRightSidebar, ToggleSidebar, Zoom,
};
use crate::kagan::main_window;
use gpui::{App, KeyBinding, Menu, MenuItem, OsAction, Task, Window};
use kg_core::WorkspaceEvent;
use kg_domain::{
    AutomationOp, Op, OpError, OpResult, PluginOp, ProjectId, SettingsOp, SkillOp, WindowOp,
};
use kg_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};

use super::Kagan;

pub(crate) fn bind(cx: &mut App) {
    super::navigation::bind(cx);
    super::tabs::bind(cx);
    cx.bind_keys(menu_keys());
    cx.bind_keys(crate::about::bindings());
    crate::kagan::main_window::bind::<About>(cx, WindowOp::About);
    cx.on_action(|_: &Docs, cx| cx.open_url(crate::about::DOCS));
    crate::kagan::main_window::bind::<Hide>(cx, WindowOp::Hide);
    crate::kagan::main_window::bind::<HideOthers>(cx, WindowOp::HideOthers);
    crate::kagan::main_window::bind::<ShowAll>(cx, WindowOp::ShowAll);
    cx.on_action(|_: &Quit, cx| super::quit::ask(cx));
    super::quit::prepare(cx);
    crate::kagan::main_window::bind::<Minimize>(cx, WindowOp::Minimize);
    crate::kagan::main_window::bind::<Zoom>(cx, WindowOp::Zoom);
    crate::kagan::main_window::bind::<Close>(cx, WindowOp::Close);
    crate::kagan::main_window::bind::<ToggleActivityLog>(cx, WindowOp::ToggleActivityLog);
    crate::kagan::main_window::bind::<crate::kagan::actions::FocusNextSection>(
        cx,
        WindowOp::FocusNextSection,
    );
    crate::kagan::main_window::bind::<crate::kagan::actions::FocusPreviousSection>(
        cx,
        WindowOp::FocusPreviousSection,
    );
    crate::HostClient::global(cx)
        .subscribe_workspace_app(cx, |event, cx| {
            if let WorkspaceEvent::Window(op) = event {
                perform(*op, cx);
            }
        })
        .detach();
}

// The application menu owns Hide, Hide Others, Minimize and Close on macOS, and its chords there
// are the standard ones. Windows and Linux own the window keys, so nothing binds them there but
// Quit, which keeps its own chord; the system closes the window with Alt+F4.
fn menu_keys() -> Vec<KeyBinding> {
    if cfg!(target_os = "macos") {
        vec![
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-h", Hide, None),
            KeyBinding::new("cmd-alt-h", HideOthers, None),
            KeyBinding::new("cmd-m", Minimize, None),
            KeyBinding::new("cmd-w", Close, None),
        ]
    } else {
        vec![KeyBinding::new("ctrl-shift-q", Quit, None)]
    }
}

pub(crate) fn refresh(cx: &mut App) {
    cx.set_menus(menus());
}

pub(crate) fn client_local(op: &Op, cx: &mut App) -> Option<Task<Result<OpResult, OpError>>> {
    match op {
        Op::Window(op) => {
            let op = *op;
            cx.defer(move |cx| perform(op, cx));
            Some(Task::ready(Ok(OpResult::Done)))
        }
        Op::Skill(SkillOp::Open) => {
            open_skills(cx);
            Some(Task::ready(Ok(OpResult::Done)))
        }
        Op::Skill(SkillOp::Start) => {
            show_later(crate::kagan::start_skill, cx);
            Some(Task::ready(Ok(OpResult::Done)))
        }
        Op::Automation(AutomationOp::Open { project_id }) => {
            open_automations(project_id.clone(), cx);
            Some(Task::ready(Ok(OpResult::Done)))
        }
        Op::Settings(SettingsOp::Open) => {
            show_later(crate::kagan::show_settings, cx);
            Some(Task::ready(Ok(OpResult::Done)))
        }
        Op::Settings(SettingsOp::Plugins) => {
            show_later(crate::kagan::show_plugin_settings, cx);
            Some(Task::ready(Ok(OpResult::Done)))
        }
        Op::Settings(SettingsOp::Project { id }) => {
            if crate::HostClient::global(cx).project(id, cx).is_none() {
                return Some(Task::ready(Err(OpError::NotFound(format!(
                    "project {id} not found"
                )))));
            }
            let id = id.clone();
            show_later(move |cx| crate::kagan::show_project_settings(id, cx), cx);
            Some(Task::ready(Ok(OpResult::Done)))
        }
        Op::Plugin(PluginOp::Start) => {
            show_later(crate::kagan::start_plugin, cx);
            Some(Task::ready(Ok(OpResult::Done)))
        }
        _ => None,
    }
}

pub(crate) fn open_skills(cx: &mut App) {
    show_later(crate::kagan::show_skills, cx);
}

pub(crate) fn open_automations(project: Option<ProjectId>, cx: &mut App) {
    show_later(move |cx| crate::kagan::show_automations(project, cx), cx);
}

fn show_later(show: impl FnOnce(&mut App) -> Task<gpui::Result<()>> + 'static, cx: &mut App) {
    cx.defer(move |cx| show_page(show(cx), cx));
}

fn show_page(show: Task<gpui::Result<()>>, cx: &mut App) {
    cx.spawn(async move |_| {
        if let Err(error) = show.await {
            kg_core::log::error(format_args!("{error}"));
        }
    })
    .detach();
}

pub(crate) fn perform(op: WindowOp, cx: &mut App) {
    match op {
        WindowOp::NextThread
        | WindowOp::PreviousThread
        | WindowOp::Thread { .. }
        | WindowOp::NextThreadNeedingYou
        | WindowOp::PreviousThreadNeedingYou => super::navigation::perform(op, cx),
        WindowOp::CommandList
        | WindowOp::ShortcutSheet
        | WindowOp::SearchThreads
        | WindowOp::SavedPrompts => {
            super::commands::perform(op, cx);
        }
        WindowOp::NextTerminal
        | WindowOp::PreviousTerminal
        | WindowOp::FocusTerminal
        | WindowOp::OpenLocalLink => super::tabs::perform(op, cx),
        WindowOp::FocusNextSection | WindowOp::FocusPreviousSection => {
            main_window::with_front(cx, |this, window, cx| {
                this.focus_section(op == WindowOp::FocusNextSection, window, cx);
            });
        }
        WindowOp::Quit => super::quit::finish(cx),
        WindowOp::Hide => cx.hide(),
        WindowOp::HideOthers => cx.hide_other_apps(),
        WindowOp::ShowAll => cx.unhide_other_apps(),
        WindowOp::About => crate::about::show(cx).detach(),
        WindowOp::Minimize => on_window(cx, |window| window.minimize_window()),
        WindowOp::Zoom => on_window(cx, |window| window.zoom_window()),
        WindowOp::Close => on_window(cx, Window::remove_window),
        WindowOp::ToggleActivityLog => main_window::with_front(cx, Kagan::toggle_log),
        WindowOp::ToggleReviewWrap => main_window::with_front(cx, |this, _, cx| {
            if this.screen.review().is_some() {
                this.layout.review.wrap = !this.layout.review.wrap;
                super::layout::save(
                    &super::layout::key(kg_domain::prefs::REVIEW_WRAP),
                    this.layout.review.wrap,
                    cx,
                );
                cx.notify();
            }
        }),
        WindowOp::ToggleReviewSplit => main_window::with_front(cx, |this, _, cx| {
            if this.screen.review().is_some() {
                this.layout.review.split = !this.layout.review.split;
                super::layout::save(
                    &super::layout::key(kg_domain::prefs::REVIEW_SPLIT),
                    this.layout.review.split,
                    cx,
                );
                cx.notify();
            }
        }),
    }
}

fn on_window(cx: &mut App, f: impl FnOnce(&mut Window)) {
    main_window::with_front(cx, |_, window, _| f(window));
}

fn menus() -> Vec<Menu> {
    vec![
        Menu {
            name: "kagan".into(),
            items: vec![
                MenuItem::action("About kagan", About),
                MenuItem::action("Check for Updates…", super::update::CheckForUpdates),
                MenuItem::Separator,
                MenuItem::action("Settings…", OpenSettings),
                MenuItem::Separator,
                MenuItem::action("Hide Kagan", Hide),
                MenuItem::action("Hide Others", HideOthers),
                MenuItem::action("Show All", ShowAll),
                MenuItem::Separator,
                MenuItem::action("Quit Kagan", Quit),
            ],
            disabled: false,
        },
        Menu {
            name: "File".into(),
            items: vec![
                MenuItem::action("New Thread", NewThread),
                MenuItem::action("Add Project…", AddProject),
                MenuItem::Separator,
                MenuItem::action("Close", Close),
            ],
            disabled: false,
        },
        Menu {
            name: "Edit".into(),
            items: vec![
                MenuItem::os_action("Undo", Undo, OsAction::Undo),
                MenuItem::os_action("Redo", Redo, OsAction::Redo),
                MenuItem::Separator,
                MenuItem::os_action("Cut", Cut, OsAction::Cut),
                MenuItem::os_action("Copy", Copy, OsAction::Copy),
                MenuItem::os_action("Paste", Paste, OsAction::Paste),
                MenuItem::Separator,
                MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
            ],
            disabled: false,
        },
        Menu {
            name: "Thread".into(),
            items: vec![
                MenuItem::action("Stop", StopThread),
                MenuItem::action("Start Again", StartAgain),
                MenuItem::action("Rename…", RenameThread),
                MenuItem::action("Archive", ArchiveThread),
                MenuItem::Separator,
                MenuItem::action("Next Thread", super::navigation::NextThread),
                MenuItem::action("Previous Thread", super::navigation::PreviousThread),
                MenuItem::action(
                    "Next Thread Needing You",
                    super::navigation::NextThreadNeedingYou,
                ),
                MenuItem::action(
                    "Previous Thread Needing You",
                    super::navigation::PreviousThreadNeedingYou,
                ),
                MenuItem::action("Thread 1", super::navigation::Thread1),
                MenuItem::action("Thread 2", super::navigation::Thread2),
                MenuItem::action("Thread 3", super::navigation::Thread3),
                MenuItem::action("Thread 4", super::navigation::Thread4),
                MenuItem::action("Thread 5", super::navigation::Thread5),
                MenuItem::action("Thread 6", super::navigation::Thread6),
                MenuItem::action("Thread 7", super::navigation::Thread7),
                MenuItem::action("Thread 8", super::navigation::Thread8),
                MenuItem::action("Thread 9", super::navigation::Thread9),
            ],
            disabled: false,
        },
        Menu {
            name: "View".into(),
            items: vec![
                MenuItem::action("Bigger", Bigger),
                MenuItem::action("Smaller", Smaller),
                MenuItem::action("Actual Size", ActualSize),
                MenuItem::Separator,
                MenuItem::action("Left Sidebar", ToggleSidebar),
                MenuItem::action("Right Sidebar", ToggleRightSidebar),
            ],
            disabled: false,
        },
        Menu {
            name: "Window".into(),
            items: vec![
                MenuItem::action("Minimize", Minimize),
                MenuItem::action("Zoom", Zoom),
                MenuItem::Separator,
                MenuItem::action("Close", Close),
            ],
            disabled: false,
        },
        help_menu(),
    ]
}

fn help_menu() -> Menu {
    Menu {
        name: "Help".into(),
        items: vec![
            MenuItem::action("kagan Docs", Docs),
            MenuItem::action("What's New", super::WhatsNew),
        ],
        disabled: false,
    }
}

use gpui_kit::component::input::InputState;
use gpui_kit::{App, AsyncApp, Context, Entity, FocusHandle, Subscription, Task, Window, actions};
use kg_core::Workspace;
use kg_domain::{
    BranchList, EnvironmentId, EnvironmentOp, EnvironmentStatus, Op, OpError, OpResult,
    PinnedSetup, ProjectId, ProjectKind, SetupFile, ThreadId, ThreadOp,
};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::{Kagan, Shown, ToggleStartFold};

pub(super) const NO_AGENT: &str =
    "No agent is installed, so kagan cannot start a thread. Install an agent, then try again.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum StartFolder {
    Project,
    Worktree,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum BranchPick {
    #[default]
    Current,
    Named(String),
    NewFrom(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ProjectIntent {
    #[default]
    Current,
    New,
    Checkout,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Panel {
    #[default]
    Closed,
    Open,
}

// The form's rest, folded into one sentence until the person asks for its controls.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Fold {
    #[default]
    Closed,
    Open,
}

#[derive(Default)]
enum Branches {
    #[default]
    Loading,
    Loaded(BranchList),
    Failed(String),
}

fn setup_announcement(setup: &PinnedSetup) -> Option<&'static str> {
    setup.mode.map(|mode| match mode {
        SetupFile::Link => ".kagan/setup is a link, so kagan will not run it.",
        SetupFile::Script => "Runs .kagan/setup in the new worktree before the program starts.",
    })
}

fn setup_script(setup: &PinnedSetup) -> Option<(&str, bool)> {
    (!setup.text.is_empty()).then_some((setup.text.as_str(), setup.truncated))
}

// A new thread that runs in the folder of an ended thread. Its folder is not chosen here.
#[derive(Clone)]
pub(super) struct Reuse {
    project: ProjectId,
    thread: ThreadId,
    environment: EnvironmentId,
    title: String,
    name: String,
    shown: String,
}

impl Reuse {
    // The ended thread's folder, when core would run a new thread in it: the thread is not
    // archived, and the folder must exist, belong to the thread's project, and be ready.
    pub(super) fn of(thread: &ThreadId, cx: &App) -> Option<Self> {
        let workspace = Workspace::global(cx).read(cx);
        let record = workspace.thread(thread)?.read(cx).record().clone();
        if record.archived_at.is_some() {
            return None;
        }
        let environment_id = record.environment_id.clone()?;
        let environment = workspace.environment(&environment_id)?.read(cx).record();
        if environment.project_id != record.project_id
            || environment.status != EnvironmentStatus::Ready
        {
            return None;
        }
        let name = environment
            .path
            .file_name()
            .map_or_default(|name| name.to_string_lossy().into_owned());
        Some(Self {
            project: record.project_id,
            thread: thread.clone(),
            environment: environment_id,
            title: record.title,
            name,
            shown: folder::shown_path(&environment.path),
        })
    }
}

/// Whether a thread runs in the chosen project's folder, as of the last window refresh.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum FolderUse {
    #[default]
    Free,
    Busy,
}

impl FolderUse {
    pub(super) fn of(busy: bool) -> Self {
        if busy { Self::Busy } else { Self::Free }
    }

    pub(super) fn is_busy(self) -> bool {
        self == Self::Busy
    }
}

#[derive(Default)]
pub(super) struct StartState {
    reuse: Option<Reuse>,
    // The thread that was shown when the screen opened, so Escape returns to it.
    pub(super) return_to: Option<ThreadId>,
    pub(super) link: Option<kg_domain::Link>,
    // The data folder's worktrees, as the line under "Runs in" shows it. Set once when the screen opens.
    pub(super) worktree_root: String,
    folder: Option<StartFolder>,
    pick: BranchPick,
    intent: ProjectIntent,
    panel: Panel,
    fold: Fold,
    // The thread's own name, typed first. Empty keeps the program's name.
    pub(super) title: Option<Entity<InputState>>,
    pub(super) title_watch: Option<Subscription>,
    pub(super) branch_focus: Option<FocusHandle>,
    pub(super) segments_focus: Option<FocusHandle>,
    pub(super) form_focus: Option<FocusHandle>,
    pub(super) scroll: gpui_kit::ScrollHandle,
    branch_query: Option<Entity<InputState>>,
    branch_watch: Option<Subscription>,
    branches: Branches,
    pub(super) busy: FolderUse,
    setup_epoch: u64,
    setup_task: Option<Task<()>>,
    setup: Option<PinnedSetup>,
    setup_open: bool,
    setup_failure: Option<OpError>,
    starting: bool,
    load: Option<Task<()>>,
    run: Option<Task<()>>,
    // The words a new plugin asks for, and the title its thread takes. Both set only by `+`.
    ask: Option<build::Ask>,
    // Why Build plugin did nothing, said under the field until the person types again.
    pub(super) ask_note: Option<&'static str>,
    ask_title: Option<String>,
    // The thread the person was on, so Cancel returns to it.
    pub(super) back: Option<ThreadId>,
    pub(super) build_opening: bool,
    pub(super) build_start: Option<Task<()>>,
    pub(super) build_thread: Option<kg_domain::ThreadId>,
    // Text to type into the new thread's program after Start, such as a skill's fork prompt.
    pub(super) prompt: Option<String>,
    // Types the fork prompt once its thread is up. Kept apart from build_start.
    pub(super) fork_follow: Option<Task<()>>,
}

impl StartState {
    pub(super) fn link(&self, program: &str) -> kg_domain::Link {
        if kg_domain::acp_command(program).is_none() {
            return kg_domain::Link::Terminal;
        }
        self.link.unwrap_or(kg_domain::Link::Acp)
    }

    // The name the person typed, or none to keep the program's name.
    pub(super) fn title_text(&self, cx: &App) -> Option<String> {
        let text = self.title.as_ref()?.read(cx).value().trim().to_owned();
        (!text.is_empty()).then_some(text)
    }

    pub(super) fn reset(&mut self) {
        self.reuse = None;
        self.return_to = None;
        self.link = None;
        self.folder = None;
        self.pick = BranchPick::Current;
        self.intent = ProjectIntent::Current;
        self.panel = Panel::Closed;
        self.fold = Fold::Closed;
        self.prompt = None;
        self.clear_ask();
        self.branch_query = None;
        self.branch_watch = None;
        self.branches = Branches::Loading;
        self.setup_epoch = self.setup_epoch.wrapping_add(1);
        self.setup_task = None;
        self.setup = None;
        self.setup_open = false;
        self.setup_failure = None;
        self.scroll = gpui_kit::ScrollHandle::default();
    }
}

impl StartState {
    // The ended thread the screen came from, so leaving the screen returns to it.
    pub(super) fn take_reuse_thread(&mut self) -> Option<ThreadId> {
        self.reuse.take().map(|reuse| reuse.thread)
    }

    pub(super) fn has_ask(&self) -> bool {
        self.ask.is_some()
    }

    pub(super) fn ask_focus(&self) -> Option<&FocusHandle> {
        self.ask.as_ref().map(build::Ask::focus)
    }

    // Where the ask leads when it is left: the welcome window unless Settings opened it.
    pub(super) fn ask_back(&self) -> build::AskBack {
        self.ask
            .as_ref()
            .map_or(build::AskBack::Welcome, |ask| ask.back_to)
    }

    // The ask is the start screen's, so leaving that screen drops its words and title too.
    pub(super) fn clear_ask(&mut self) {
        self.ask = None;
        self.ask_note = None;
        self.ask_title = None;
        self.back = None;
    }

    // Another project for the plugin ask: its words and title stay, the project's own
    // branches and setup are read again.
    pub(super) fn follow_project(&mut self) {
        self.pick = BranchPick::Current;
        self.folder = None;
        self.branches = Branches::Loading;
        self.setup = None;
        self.setup_epoch = self.setup_epoch.wrapping_add(1);
        self.setup_failure = None;
    }
}

fn base_of(branches: &BranchList) -> Option<String> {
    branches.current.clone().or_else(|| branches.head.clone())
}

fn base_label(branches: &BranchList) -> String {
    match &branches.current {
        Some(current) => current.clone(),
        None => branches
            .head
            .as_deref()
            .map_or_else(|| "HEAD".into(), |head| head.chars().take(7).collect()),
    }
}

async fn pinned_setup(project: ProjectId, rev: String, cx: &mut AsyncApp) -> Option<PinnedSetup> {
    let read = cx.update(|cx| {
        Workspace::dispatch(
            Op::Environment(EnvironmentOp::Setup {
                project_id: project,
                rev,
            }),
            cx,
        )
    });
    match read.await {
        Ok(OpResult::Setup(setup)) => setup,
        _ => None,
    }
}

fn project_path(project: &ProjectId, cx: &App) -> Option<PathBuf> {
    Workspace::global(cx)
        .read(cx)
        .project(project)
        .map(|project| project.read(cx).record().path.clone())
}

fn project_kind(project: &ProjectId, cx: &App) -> Option<ProjectKind> {
    Workspace::global(cx)
        .read(cx)
        .project(project)
        .map(|project| project.read(cx).record().kind)
}

// Waits for the new thread to show its prompt, then pastes the text once the screen settles.
// Returns false when it did not paste, after 15 seconds or when the paste fails.
async fn follow_prompt(id: ThreadId, text: String, cx: &mut AsyncApp) -> bool {
    let started = Instant::now();
    let mut previous = None;
    let mut changed = Instant::now();
    while started.elapsed() < Duration::from_secs(15) {
        cx.background_executor()
            .timer(Duration::from_millis(100))
            .await;
        let grid = cx.update(|cx| Workspace::global(cx).read(cx).grid(&id, None));
        if let Some(grid) = grid
            && grid
                .lines
                .iter()
                .flatten()
                .any(|cell| !cell.c.is_whitespace())
        {
            if previous.as_ref() != Some(&grid) {
                changed = Instant::now();
                previous = Some(grid);
            } else if changed.elapsed() >= Duration::from_secs(1) {
                let task = cx.update(|cx| {
                    Workspace::dispatch(
                        Op::Thread(ThreadOp::Paste {
                            id: id.clone(),
                            text: Some(text.clone()),
                            file: None,
                            terminal: None,
                        }),
                        cx,
                    )
                });
                return task.await.is_ok();
            }
        }
    }
    false
}

mod branches;
mod build;
mod fold;
pub(crate) mod folder;
mod menu;
mod render;
mod setup;

pub(super) use menu::{BRANCH_CONTEXT, CloseBranchMenu};
pub(in crate::kagan) use render::form_width;

pub(crate) const START_CONTEXT: &str = "NewThreadScreen";
// The form's controls. Enter is theirs (a focused button activates itself), so this context
// stops the screen's Enter binding from reaching them.
pub(crate) const CONTROLS_CONTEXT: &str = "NewThreadControls";

actions!(kagan, [LeaveStart, StartThread]);

#[cfg(test)]
impl Kagan {
    pub(crate) fn focus_start_form(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = &self.start.form_focus {
            window.focus(form, cx);
        }
    }
}

impl Kagan {
    // Enter starts the thread only when Start is enabled, the same test that draws it enabled.
    pub(super) fn start_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Shown::Start(project) = self.screen.shown() else {
            return;
        };
        // The script has no answer yet: the default is Run.
        if let Some((project, hash)) = self.setup_pending() {
            self.choose_setup(project, hash, true, window, cx);
            return;
        }
        if self.start.ask.is_some() {
            self.build_plugin(window, cx);
            return;
        }
        let kind = project_kind(project, cx);
        if self.start_ready(kind, cx) {
            self.start(window, cx);
        }
    }

    pub(super) fn start_ready(&self, kind: Option<ProjectKind>, cx: &App) -> bool {
        kind.is_some_and(|kind| self.start_environment(kind).is_some())
            && self.setup_ready()
            && !self.start.starting
            && self.picker.read(cx).command(cx).is_ok()
    }

    // Escape first closes an open branch menu, then an open program card, and leaves the screen only
    // when neither was open. The title keeps its words because closing a card does not reload it.
    pub(super) fn escape_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Escape unwinds one layer: the branch menu over the screen closes before the setup's
        // answer is given.
        if self.close_branch_menu(window, cx) {
            cx.notify();
            return;
        }
        if self.picker.read(cx).card_open() {
            self.picker
                .update(cx, |picker, cx| picker.close_list(window, cx));
            return;
        }
        // A setup script with no answer yet: Escape says Skip and starts without it.
        if let Some((project, hash)) = self.setup_pending() {
            self.choose_setup(project, hash, false, window, cx);
            return;
        }
        self.leave_start(window, cx);
    }

    // Cancel leaves the screen, and a branch menu open over it closes with it. The thread that was
    // shown when the screen opened comes back, with the control that opened it.
    pub(super) fn leave_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_branch_menu(window, cx);
        let ask_back = self.start.ask_back();
        match self
            .start
            .take_reuse_thread()
            .or_else(|| self.start.return_to.take())
        {
            Some(thread) => self.select(thread, window, cx),
            None => self.show_work(Shown::Nothing, window, cx),
        }
        // The page the ask left is the one the person was reading, and its section list keeps the
        // keyboard. Deferred, so the start screen's own focus restore no longer applies.
        if ask_back == build::AskBack::Installed {
            cx.defer_in(window, |this, window, cx| {
                this.manage_plugins(window, cx);
            });
        }
        // `+` opens over the thread the person was on, so Cancel puts it back.
        if let Some(thread) = self.start.back.take()
            && self.record(&thread, cx).is_some()
        {
            self.select(thread, window, cx);
            self.return_focus(super::screen::FocusReturn::Center, window, cx);
            cx.notify();
            return;
        }
        self.return_focus(super::screen::FocusReturn::Center, window, cx);
        self.tell_host(window, cx);
        cx.notify();
    }

    // The script failed and was not changed since, so Start runs the setup again.
    pub(super) fn setup_retry_pending(&self) -> bool {
        self.start
            .setup_failure
            .as_ref()
            .is_some_and(|failure| !matches!(failure, OpError::SetupChanged(_)))
    }

    pub(super) fn start_heading(&self, project_name: &str) -> String {
        match &self.start.reuse {
            Some(reuse) => format!("New thread beside “{}”", reuse.title),
            None => format!(
                "{} in {project_name}",
                self.start.ask_title.as_deref().unwrap_or("New thread")
            ),
        }
    }

    // Tab walks the form and scrolls the control it lands on into view, so the foot is reachable
    // without a pointer even when the form is taller than the page.
    pub(super) fn start_next_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus_next(cx);
        self.reveal_start(window, cx);
    }

    pub(super) fn start_previous_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus_prev(cx);
        self.reveal_start(window, cx);
    }

    fn reveal_start(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(focus) = window.focused(cx) else {
            return;
        };
        let Some(field) = crate::ui_registry::bounds_for_focus(window, &focus) else {
            return;
        };
        let viewport = self.start.scroll.bounds();
        if viewport.size.height <= gpui_kit::px(0.) {
            return;
        }
        let margin = gpui_kit::px(crate::theme::space(crate::theme::SpaceStep::Xl, cx));
        let current = self.start.scroll.offset();
        let y = if field.bottom() + margin > viewport.bottom() {
            current.y - (field.bottom() + margin - viewport.bottom())
        } else if field.top() - margin < viewport.top() {
            current.y + (viewport.top() - (field.top() - margin))
        } else {
            return;
        };
        self.start.scroll.set_offset(gpui_kit::point(current.x, y));
        cx.notify();
    }

    pub(super) fn toggle_start_fold(
        &mut self,
        _: &ToggleStartFold,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start.fold = match self.start.fold {
            Fold::Open => Fold::Closed,
            Fold::Closed => Fold::Open,
        };
        cx.notify();
    }

    pub(super) fn remember_worktree_root(&mut self, cx: &App) {
        let root = Workspace::global(cx).read(cx).data_dir().join("worktrees");
        self.start.worktree_root = folder::shown_path(&root);
    }

    pub(in crate::kagan) fn new_thread_here(
        &mut self,
        thread: &ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(reuse) = Reuse::of(thread, cx) else {
            return;
        };
        // The folder is the only choice here, so the branches are not read.
        self.open_start(&reuse.project, window, cx);
        self.start.reuse = Some(reuse);
        cx.notify();
    }
}

#[cfg(test)]
#[path = "start_test.rs"]
mod tests;

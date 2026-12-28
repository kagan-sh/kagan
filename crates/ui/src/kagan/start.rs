use crate::kagan::start::state::{
    Ask, AskBack, BranchPick, Branches, Fold, FolderUse, Panel, ProjectIntent, Reuse, StartState,
};
use gpui::{App, AsyncApp, Context, FocusHandle, Window, actions};
use kg_domain::{
    EnvironmentOp, EnvironmentStatus, Op, OpError, OpResult, PinnedSetup, ProjectId, ProjectKind,
    SetupFile, ThreadId, ThreadOp,
};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::Kagan;
use crate::kagan::actions::ToggleStartFold;
use crate::kagan::screen::state::Shown;

pub(super) const NO_AGENT: &str =
    "No agent is installed, so kagan cannot start a thread. Install an agent, then try again.";

fn setup_announcement(setup: &PinnedSetup) -> Option<&'static str> {
    setup.mode.map(|mode| match mode {
        SetupFile::Link => ".kagan/setup is a link, so kagan will not run it.",
        SetupFile::Script => "Runs .kagan/setup in the new worktree before the program starts.",
    })
}

fn setup_script(setup: &PinnedSetup) -> Option<(&str, bool)> {
    (!setup.text.is_empty()).then_some((setup.text.as_str(), setup.truncated))
}

impl Reuse {
    // The ended thread's folder, when core would run a new thread in it: the thread is not
    // archived, and the folder must exist, belong to the thread's project, and be ready.
    pub(super) fn of(thread: &ThreadId, cx: &App) -> Option<Self> {
        let client = crate::HostClient::global(cx);
        let record = client.thread(thread, cx)?;
        if record.archived_at.is_some() {
            return None;
        }
        let environment_id = record.environment_id.clone()?;
        let environment = client.environment(&environment_id, cx)?;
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

impl FolderUse {
    pub(super) fn of(busy: bool) -> Self {
        if busy { Self::Busy } else { Self::Free }
    }

    pub(super) fn is_busy(self) -> bool {
        self == Self::Busy
    }
}

impl StartState {
    pub(super) fn link(&self, program: &str, cx: &App) -> kg_domain::Link {
        if !super::picker::mark::is_acp_program(program, cx) {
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
        self.project_picker = None;
        self.clear_ask();
        self.branch_query = None;
        self.branch_watch = None;
        self.branches = Branches::Loading;
        self.setup_epoch = self.setup_epoch.wrapping_add(1);
        self.setup_task = None;
        self.setup = None;
        self.setup_open = false;
        self.setup_failure = None;
        self.scroll = gpui::ScrollHandle::default();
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
        self.ask.as_ref().map(Ask::focus)
    }

    // Where the ask leads when it is left: the welcome window unless Settings opened it.
    pub(super) fn ask_back(&self) -> AskBack {
        self.ask
            .as_ref()
            .map_or(AskBack::Welcome, |ask| ask.back_to)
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
        self.intent = ProjectIntent::Current;
        self.panel = Panel::Closed;
        self.folder = None;
        self.branches = Branches::Loading;
        self.setup = None;
        self.setup_open = false;
        self.setup_epoch = self.setup_epoch.wrapping_add(1);
        self.setup_failure = None;
    }
}

async fn pinned_setup(project: ProjectId, rev: String, cx: &mut AsyncApp) -> Option<PinnedSetup> {
    let read = cx.update(|cx| {
        let op = Op::Environment(EnvironmentOp::Setup {
            project_id: project,
            rev,
        });
        crate::kagan::dispatch::send(op, cx)
    });
    match read.await {
        Ok(OpResult::Setup(setup)) => setup,
        _ => None,
    }
}

fn project_path(project: &ProjectId, cx: &App) -> Option<PathBuf> {
    crate::HostClient::global(cx)
        .project(project, cx)
        .map(|project| project.path)
}

fn project_kind(project: &ProjectId, cx: &App) -> Option<ProjectKind> {
    crate::HostClient::global(cx)
        .project(project, cx)
        .map(|project| project.kind)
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
        let grid = cx.update(|cx| crate::kagan::dispatch::grid(&id, None, cx));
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
                    let op = Op::Thread(ThreadOp::Paste {
                        id: id.clone(),
                        text: Some(text.clone()),
                        file: None,
                        terminal: None,
                    });
                    crate::kagan::dispatch::send(op, cx)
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
mod project;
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
            crate::kagan::person::with_person_action(|action| {
                self.choose_setup(project, hash, true, action, window, cx);
            });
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
        if self.close_project_picker(window, cx) {
            return;
        }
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
            crate::kagan::person::with_person_action(|action| {
                self.choose_setup(project, hash, false, action, window, cx);
            });
            return;
        }
        self.leave_start(window, cx);
    }

    // Cancel leaves the screen, and a branch menu open over it closes with it. The thread that was
    // shown when the screen opened comes back, with the control that opened it.
    pub(super) fn leave_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start.project_picker = None;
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
        if ask_back == AskBack::Installed {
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
        if let Some(focus) = window.focused(cx)
            && super::focus_ring::reveal_focus(
                &self.start.scroll,
                &focus,
                window,
                crate::theme::SpaceStep::Xl,
                cx,
            )
        {
            cx.notify();
        }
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
        self.start.worktree_root = crate::HostClient::global(cx)
            .data_dir(cx)
            .map_or_default(|data_dir| folder::shown_path(&data_dir.join("worktrees")));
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

pub(super) mod state;
#[cfg(test)]
#[path = "start_test.rs"]
mod tests;

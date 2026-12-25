use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kg_domain::{
    EventKind, MessageOrigin, OpError, OpResult, SelectMode, ThreadId, ThreadOp, ThreadStatus,
};
use kg_terminal::{Grid, Launch, Terminal, View};

use crate::common::missing;
use crate::host::database::Result;
use crate::workspace::{WorkspaceCx, WorkspaceHandle};
use crate::{Workspace, WorkspaceEvent};

use super::agent;
use super::conversation::Start;
use super::resolve_program;
use super::run_state::{Run, Shown};
use super::status::{record_start_failure, status};

mod exit;
mod host;
mod screen;
mod turn;

pub(crate) use exit::exited;
pub(crate) use host::wake_on;
pub(super) use host::{COLS, ROWS, utf8_locale, wake_sender};
pub(crate) use screen::follow_terminals;
#[cfg(test)]
pub(crate) use screen::remember;
pub(crate) use turn::{begin_run, done, hook as turn_hook, waiting};

#[cfg(test)]
pub(super) use turn::{Spin, busy, follow};

const READY_POLL: Duration = Duration::from_millis(20);
const READY_QUIET: Duration = Duration::from_secs(1);
const READY_DEADLINE: Duration = Duration::from_secs(5);

enum Readiness {
    Running(Grid),
    Stopped,
    Exited,
}

fn readiness(workspace: &crate::Workspace, id: &ThreadId, stops: u64) -> Readiness {
    let Some(run) = workspace.runs.get(id) else {
        return Readiness::Stopped;
    };
    if run.stops != stops || run.stopping.is_some() {
        return Readiness::Stopped;
    }
    let Some(Shown::Running(terminal)) = &run.shown else {
        return Readiness::Exited;
    };
    if terminal.exited() {
        return Readiness::Exited;
    }
    Readiness::Running(terminal.view().grid())
}

pub(crate) async fn ready(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
    let stops = handle.update(|workspace, _| workspace.run_mut(id).stops)?;
    let runtime = handle.runtime()?;
    let start = runtime.now();
    let deadline = start + READY_DEADLINE;
    let mut last: Option<Grid> = None;
    let mut quiet_since: Option<Instant> = None;
    loop {
        let grid = match handle.read(|workspace, _| readiness(workspace, id, stops))? {
            Readiness::Running(grid) => grid,
            Readiness::Stopped => {
                return Err(OpError::Failed(
                    "the agent was stopped while starting".into(),
                ));
            }
            Readiness::Exited => {
                return Err(OpError::Failed("the program ended while starting".into()));
            }
        };
        if grid.bracketed_paste {
            return Ok(());
        }
        let now = runtime.now();
        let shows_output = grid.lines.iter().flatten().any(|cell| cell.c != ' ');
        if last.as_ref().map_or(shows_output, |seen| *seen != grid) {
            quiet_since = Some(now);
        }
        last = Some(grid);
        if quiet_since.is_some_and(|at| now.saturating_duration_since(at) >= READY_QUIET)
            || now >= deadline
        {
            return Ok(());
        }
        runtime.timer(READY_POLL).await;
    }
}

pub(crate) async fn start(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    start: Start,
    stops: u64,
) -> Result<()> {
    let record = handle.read_thread(id, |thread| thread.record.clone())?;
    let size = handle.update(|workspace, _| {
        workspace
            .runs
            .get(&record.id)
            .and_then(|run| run.size)
            .unwrap_or((COLS, ROWS))
    })?;
    handle.hold(crate::workspace::Hold::Start).await;
    // Taken before the program starts, so what it begins in that moment counts as after the start.
    let at = handle.time()?;
    let spawned = match handle.thread_folder(id) {
        Ok(folder) => spawn(handle, &record, folder, size, start).await,
        Err(error) => Err(error),
    };
    match spawned {
        Ok(terminal) => {
            let kept = handle.update(|workspace, cx| {
                let run = workspace.run_mut(&record.id);
                if run.stops != stops {
                    return false;
                }
                run.shown = Some(Shown::Running(Box::new(terminal)));
                follow_terminals(workspace, cx);
                true
            })?;
            if !kept {
                return Err(OpError::Failed(
                    "the agent was stopped while starting".into(),
                ));
            }
            handle
                .events_at(record.id, at, vec![EventKind::Started])
                .await?;
            status(handle, id, ThreadStatus::Active).await
        }
        Err(error) => record_start_failure(handle, id, error).await,
    }
}

async fn spawn(
    handle: &WorkspaceHandle,
    record: &kg_domain::Thread,
    folder: PathBuf,
    (cols, rows): (u16, u16),
    start: Start,
) -> Result<Terminal> {
    let environment = handle.program_environment();
    let home = handle.program_home();
    let program = resolve_program(&record.provider, environment.as_ref(), home.as_deref())
        .map_err(|error| OpError::Invalid(error.to_string()))?;
    let integration = agent::integrate(handle, record, &folder, start).await?;
    handle.update(|workspace, cx| {
        let source = if integration.hooks {
            crate::thread::turn_state::Source::Hook
        } else {
            crate::thread::turn_state::Source::Undecided
        };
        turn::begin_run(workspace, &record.id, source, cx);
    })?;
    let args = integration.args.into_iter().chain(program.args).collect();
    let mut env = integration.env;
    let runtime = handle.runtime()?;
    if let Some(locale) = runtime.spawn_blocking(utf8_locale).await {
        env.push(("LANG".into(), locale.into()));
    }
    let launch = Launch {
        program: program.path.clone().into(),
        args,
        cwd: Some(folder.clone()),
        env,
    };
    let wake = wake_sender(handle);
    let terminal = Terminal::spawn(launch, cols, rows)
        .map_err(|error| OpError::Failed(start_failure(&program.path, &folder, &error)))?;
    if let Some(wake) = wake {
        wake_on(terminal.view(), wake);
    }
    Ok(terminal)
}

fn start_failure(program: &Path, folder: &Path, error: &std::io::Error) -> String {
    format!(
        "could not start {} in {}: {error}",
        program.display(),
        folder.display()
    )
}

pub(crate) async fn submit(handle: &WorkspaceHandle, id: &ThreadId, text: &str) -> Result<String> {
    let (typed, written) = handle.update(|workspace, _cx| match workspace.shown(id) {
        Some(Shown::Running(terminal)) => terminal.submit(text).map_err(|error| refused(&error)),
        Some(Shown::Ended(_)) => Err(OpError::Invalid("the program has ended".into())),
        None => {
            let archived = WorkspaceCx::thread(workspace, id, |thread| {
                thread.record().archived_at.is_some()
            })
            .unwrap_or(false);
            Err(no_screen(id, archived))
        }
    })??;
    // A blocking recv would pin a background worker and starve Stop and the DB.
    // Park on the executor timer; the writer must not wake GPUI tasks (the test scheduler forbids it).
    let runtime = handle.runtime()?;
    let timer = runtime.clone();
    runtime
        .spawn(async move {
            loop {
                match written.try_recv() {
                    Ok(result) => break result,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        timer.timer(Duration::from_millis(2)).await;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        break Err(std::io::Error::other("terminal is closed"));
                    }
                }
            }
        })
        .await
        .map_err(|error| OpError::Invalid(error.to_string()))?;
    Ok(typed)
}

pub(crate) async fn send(
    handle: &WorkspaceHandle,
    id: ThreadId,
    text: &str,
    origin: Option<MessageOrigin>,
) -> Result<OpResult> {
    let typed = submit(handle, &id, text).await?;
    handle.update(|workspace, cx| {
        let now = workspace.runtime.now();
        turn::note_submit(workspace, &id, now, cx);
    })?;
    handle
        .events(
            id,
            vec![EventKind::Message {
                role: kg_domain::Role::User,
                text: typed,
                message_id: None,
                origin,
                attachments: Vec::new(),
            }],
        )
        .await?;
    Ok(OpResult::Done)
}

pub(crate) fn run(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    number: Option<u32>,
    op: ThreadOp,
) -> Result<OpResult> {
    // Scrolling and selecting move the view, so the window redraws even when nothing else changed.
    let moves_view = matches!(op, ThreadOp::Scroll { .. } | ThreadOp::Select { .. });
    handle.update(|workspace, cx| {
        let archived = WorkspaceCx::thread(workspace, id, |thread| {
            thread.record().archived_at.is_some()
        })
        .unwrap_or(false);
        if number.is_none()
            && matches!(&op, ThreadOp::Input { .. } | ThreadOp::Paste { .. })
            && workspace.shown(id).is_none()
        {
            return Err(no_screen(id, archived));
        }
        if number.is_none()
            && let ThreadOp::Resize { cols, rows, .. } = &op
        {
            workspace.run_mut(id).size = Some((*cols, *rows));
        }
        if number.is_none() {
            let now = workspace.runtime.now();
            match &op {
                ThreadOp::Input { text, .. } => {
                    typed(workspace, id, text, now);
                    if text.ends_with('\r') {
                        turn::note_submit(workspace, id, now, cx);
                    }
                }
                ThreadOp::Paste { .. } => typed(workspace, id, "", now),
                _ => {}
            }
        }
        let result = if let Some(number) = number {
            super::extra::find(workspace, id, number)
                .ok_or_else(|| missing("terminal", &number))
                .map(|terminal| act(Some(terminal), terminal.view(), op))
        } else {
            workspace
                .shown(id)
                .ok_or_else(|| missing("thread", id))
                .map(|shown| act(shown.running(), shown.view(), op))
        }?
        .map_err(|error| refused(&error));
        if moves_view {
            cx.emit(WorkspaceEvent::Screen((*id).clone(), number));
        }
        result
    })?
}

// `full` is not `invalid`: a client can tell a program that is not reading from a bad request.
fn refused(error: &std::io::Error) -> OpError {
    if error.kind() == std::io::ErrorKind::QuotaExceeded {
        OpError::Full(error.to_string())
    } else {
        OpError::Invalid(error.to_string())
    }
}

// Why there is no screen to type into: the archive took it, so the person is told to restore the
// thread, not shown the id of a thread that is still there.
fn no_screen(id: &ThreadId, archived: bool) -> OpError {
    if archived {
        OpError::Invalid("this thread is archived; restore it to type".into())
    } else {
        missing("thread", id)
    }
}

// An ended program has no pty: input is refused, and the view and the text still work.
fn act(running: Option<&Terminal>, view: &View, op: ThreadOp) -> std::io::Result<OpResult> {
    match (op, running) {
        (ThreadOp::Input { text, .. }, Some(terminal)) => {
            terminal.write(text.into_bytes()).map(|()| OpResult::Done)
        }
        (ThreadOp::Paste { text, .. }, Some(terminal)) => terminal
            .paste(text.as_deref().unwrap_or(""))
            .map(|()| OpResult::Done),
        (ThreadOp::Input { .. } | ThreadOp::Paste { .. }, None) => {
            Err(std::io::Error::other("the program has ended"))
        }
        (ThreadOp::Resize { cols, rows, .. }, Some(terminal)) => {
            terminal.resize(cols, rows).map(|()| OpResult::Done)
        }
        (ThreadOp::Report { bytes, .. }, Some(terminal)) => {
            terminal.report(bytes).map(|()| OpResult::Done)
        }
        (ThreadOp::Resize { .. } | ThreadOp::Report { .. }, None) => Ok(OpResult::Done),
        (ThreadOp::Scroll { lines, .. }, _) => {
            view.scroll(lines);
            Ok(OpResult::Done)
        }
        (
            ThreadOp::Select {
                mode,
                column,
                row,
                right,
                ..
            },
            _,
        ) => {
            view.select(terminal_mode(mode), column, row, right);
            Ok(OpResult::Done)
        }
        (ThreadOp::Copy { .. }, _) => {
            Ok(view.take_selection().map_or(OpResult::Done, OpResult::Text))
        }
        (
            ThreadOp::Screen {
                scrollback, lines, ..
            },
            _,
        ) => screen_result(scrollback, lines, || view.transcript(), || view.screen()),
        _ => Err(std::io::Error::other("not a terminal operation")),
    }
}

fn screen_result(
    scrollback: bool,
    lines: Option<u32>,
    transcript: impl FnOnce() -> String,
    view: impl FnOnce() -> String,
) -> std::io::Result<OpResult> {
    if let Some(count) = lines {
        if !scrollback {
            return Err(std::io::Error::other("--lines needs --scrollback"));
        }
        if !(1..=10_000).contains(&count) {
            return Err(std::io::Error::other("--lines must be from 1 to 10000"));
        }
        return Ok(OpResult::Screen(last_rows(&transcript(), count)));
    }
    Ok(OpResult::Screen(if scrollback {
        transcript()
    } else {
        view()
    }))
}

fn last_rows(transcript: &str, count: u32) -> String {
    let rows: Vec<&str> = transcript.lines().collect();
    let count = count as usize;
    if rows.len() <= count {
        return transcript.to_owned();
    }
    rows[rows.len() - count..].join("\n")
}

fn terminal_mode(mode: SelectMode) -> kg_terminal::SelectMode {
    match mode {
        SelectMode::Simple => kg_terminal::SelectMode::Simple,
        SelectMode::Word => kg_terminal::SelectMode::Word,
        SelectMode::Line => kg_terminal::SelectMode::Line,
        SelectMode::Block => kg_terminal::SelectMode::Block,
        SelectMode::Extend => kg_terminal::SelectMode::Extend,
    }
}

impl Workspace {
    pub(crate) fn run_mut(&mut self, id: &ThreadId) -> &mut Run {
        self.runs.entry(id.clone()).or_default()
    }

    pub(crate) fn shown(&self, id: &ThreadId) -> Option<&Shown> {
        self.runs.get(id)?.shown.as_ref()
    }

    /// Each live terminal's containment: the thread, its extra terminal's number (`None` for the program's), and what it is.
    pub(crate) fn live_containments(&self) -> Vec<(ThreadId, Option<u32>, String)> {
        self.runs
            .iter()
            .flat_map(|(id, run)| {
                let program = match &run.shown {
                    Some(Shown::Running(terminal)) => Some((None, terminal.as_ref())),
                    _ => None,
                };
                program
                    .into_iter()
                    .chain(
                        run.extras
                            .open
                            .iter()
                            .map(|(number, terminal)| (Some(*number), terminal)),
                    )
                    .map(move |(number, terminal)| {
                        (id.clone(), number, terminal.containment().to_string())
                    })
            })
            .collect()
    }

    /// A terminal's screen as cells, for a window in this process: the program's, or an extra one by number.
    #[must_use]
    pub fn grid(
        &self,
        id: &ThreadId,
        terminal: Option<u32>,
    ) -> Option<std::sync::Arc<kg_terminal::Grid>> {
        if let Some(number) = terminal {
            return super::extra::find(self, id, number).map(|terminal| terminal.view().grid_arc());
        }
        self.shown(id).map(|shown| shown.view().grid_arc())
    }
}

pub(crate) fn kill(workspace: &mut Workspace, id: &ThreadId) {
    workspace.runs.remove(id);
    workspace.touch();
}

#[cfg(test)]
mod tests;

// Text the person has not sent yet may still be a draft; wait this long after its last key.
const DRAFT_HOLD: Duration = Duration::from_secs(30);

fn typed(workspace: &mut Workspace, id: &ThreadId, text: &str, now: Instant) {
    if text.ends_with('\r') {
        workspace.run_mut(id).held_until = Some(now + crate::TYPING_QUIET);
    } else {
        hold(workspace, id, now + DRAFT_HOLD);
    }
}

fn hold(workspace: &mut Workspace, id: &ThreadId, until: Instant) {
    let run = workspace.run_mut(id);
    run.held_until = Some(run.held_until.map_or(until, |held| held.max(until)));
}

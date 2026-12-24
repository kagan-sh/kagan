use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{App, AsyncApp, Entity, WeakEntity};
use kg_domain::{
    EventKind, MessageOrigin, OpError, OpResult, SelectMode, ThreadId, ThreadOp, ThreadStatus,
};
use kg_terminal::{Launch, Terminal, View};

use crate::host::database::Result;
use crate::workspace::{clock::closed, clock::missing};
use crate::{
    workspace::core::Workspace, workspace::core::WorkspaceEvent, workspace::entity::Thread,
};

use super::agent::{self, Start};
use super::halt::status;
use crate::thread::program::resolve_program;
pub(crate) use crate::thread::state::{Run, Shown};

mod exit;
mod screen;
mod turn;

pub(super) fn wake_sender(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
) -> Option<async_channel::Sender<()>> {
    this.read_with(cx, |workspace, _| workspace.watch.tx.clone())
        .ok()
}

pub(crate) fn wake_on(view: &View, wake: async_channel::Sender<()>) {
    view.on_wake(move || {
        let _ = wake.try_send(());
    });
}

pub(crate) use exit::{exit_end, exited, request_stop, start_again};
pub(crate) use screen::follow_terminals;
#[cfg(test)]
pub(crate) use screen::remember;
pub(crate) use turn::{begin_run, done, hook as turn_hook, waiting};

#[cfg(test)]
pub(super) use turn::{Spin, busy, follow};

pub(crate) const EXIT_RECHECK: Duration = Duration::from_millis(50);
pub(super) const COLS: u16 = 80;
pub(super) const ROWS: u16 = 24;

pub(crate) async fn start(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    start: Start,
    cx: &mut AsyncApp,
) -> Result<()> {
    let record = thread.read_with(cx, |thread, _| thread.record.clone());
    let size = this
        .update(cx, |workspace, _| {
            workspace
                .runs
                .get(&record.id)
                .and_then(|run| run.size)
                .unwrap_or((COLS, ROWS))
        })
        .map_err(closed)?;
    crate::workspace::core::hold(this, crate::workspace::core::Hold::Start, cx).await;
    // Taken before the program starts, so what it begins in that moment counts as after the start.
    let at = crate::workspace::clock::time(this, cx)?;
    let spawned = match crate::thread::lookup::thread_folder(this, thread, cx) {
        Ok(folder) => spawn(this, &record, folder, size, start, cx).await,
        Err(error) => Err(error),
    };
    match spawned {
        Ok(terminal) => {
            this.update(cx, |workspace, cx| {
                workspace.run_mut(&record.id).shown = Some(Shown::Running(Box::new(terminal)));
                follow_terminals(workspace, cx);
            })
            .map_err(closed)?;
            Workspace::events_at(this, record.id, at, vec![EventKind::Started], cx).await?;
            status(this, thread, ThreadStatus::Active, cx).await
        }
        Err(error) => crate::thread::failure::record_start_failure(this, thread, error, cx).await,
    }
}

async fn spawn(
    this: &WeakEntity<Workspace>,
    record: &kg_domain::Thread,
    folder: PathBuf,
    (cols, rows): (u16, u16),
    start: Start,
    cx: &mut AsyncApp,
) -> Result<Terminal> {
    let environment = crate::workspace::program::program_environment_of(this, cx);
    let home = crate::workspace::program::program_home_of(this, cx);
    let program = resolve_program(&record.provider, environment.as_ref(), home.as_deref())
        .map_err(|error| OpError::Invalid(error.to_string()))?;
    let integration = agent::integrate(this, record, &folder, start, cx).await?;
    this.update(cx, |workspace, cx| {
        let source = if integration.hooks {
            crate::thread::turn_state::Source::Hook
        } else {
            crate::thread::turn_state::Source::Undecided
        };
        turn::begin_run(workspace, &record.id, source, cx);
    })
    .map_err(closed)?;
    let args = integration.args.into_iter().chain(program.args).collect();
    let mut env = integration.env;
    let runtime = crate::workspace::clock::runtime(this, cx)?;
    if let Some(locale) = runtime.spawn_blocking(utf8_locale).await {
        env.push(("LANG".into(), locale.into()));
    }
    let launch = Launch {
        program: program.path.clone().into(),
        args,
        cwd: Some(folder.clone()),
        env,
    };
    let wake = wake_sender(this, cx);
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

#[cfg(not(unix))]
pub(super) fn utf8_locale() -> Option<String> {
    None
}

#[cfg(unix)]
pub(super) fn utf8_locale() -> Option<String> {
    static INSTALLED: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    if ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .any(|key| std::env::var(key).is_ok_and(|value| is_utf8(&value)))
    {
        return None;
    }
    INSTALLED.get_or_init(installed_utf8_locale).clone()
}

#[cfg(unix)]
fn installed_utf8_locale() -> Option<String> {
    let output = std::process::Command::new("locale")
        .arg("-a")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let locales = String::from_utf8_lossy(&output.stdout);
    let preferred = if cfg!(target_os = "macos") {
        "en_US"
    } else {
        "C"
    };
    locales
        .lines()
        .find(|locale| {
            locale
                .split('.')
                .next()
                .is_some_and(|name| name.eq_ignore_ascii_case(preferred))
                && is_utf8(locale)
        })
        .or_else(|| locales.lines().find(|locale| is_utf8(locale)))
        .map(str::to_owned)
}

#[cfg(unix)]
fn is_utf8(locale: &str) -> bool {
    locale
        .to_ascii_lowercase()
        .replace('-', "")
        .contains("utf8")
}

pub(crate) async fn submit(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    text: &str,
    cx: &mut AsyncApp,
) -> Result<String> {
    let (typed, written) = this
        .update(cx, |workspace, cx| match workspace.shown(id) {
            Some(Shown::Running(terminal)) => {
                terminal.submit(text).map_err(|error| refused(&error))
            }
            Some(Shown::Ended(_)) => Err(OpError::Invalid("the program has ended".into())),
            None => Err(no_screen(workspace, id, cx)),
        })
        .map_err(closed)??;
    // A blocking recv would pin a background worker and starve Stop and the DB.
    // Park on the executor timer; the writer must not wake GPUI tasks (the test scheduler forbids it).
    let runtime = crate::workspace::clock::runtime(this, cx)?;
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
    this: &WeakEntity<Workspace>,
    id: ThreadId,
    text: &str,
    origin: Option<MessageOrigin>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let typed = submit(this, &id, text, cx).await?;
    this.update(cx, |workspace, cx| {
        let now = workspace.runtime.now();
        turn::note_submit(workspace, &id, now, cx);
    })
    .map_err(closed)?;
    Workspace::events(
        this,
        id,
        vec![EventKind::Message {
            role: kg_domain::Role::User,
            text: typed,
            message_id: None,
            origin,
            attachments: Vec::new(),
        }],
        cx,
    )
    .await?;
    Ok(OpResult::Done)
}

pub(crate) fn run(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    number: Option<u32>,
    op: ThreadOp,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    // Scrolling and selecting move the view, so the window redraws even when nothing else changed.
    let moves_view = matches!(op, ThreadOp::Scroll { .. } | ThreadOp::Select { .. });
    this.update(cx, |workspace, cx| {
        if number.is_none()
            && matches!(&op, ThreadOp::Input { .. } | ThreadOp::Paste { .. })
            && workspace.shown(id).is_none()
        {
            return Err(no_screen(workspace, id, cx));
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
                    super::notify::typed(workspace, id, text, now);
                    if text.ends_with('\r') {
                        turn::note_submit(workspace, id, now, cx);
                    }
                }
                ThreadOp::Paste { .. } => super::notify::typed(workspace, id, "", now),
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
    })
    .map_err(closed)?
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
fn no_screen(workspace: &Workspace, id: &ThreadId, cx: &App) -> OpError {
    let archived = workspace
        .thread(id)
        .is_some_and(|thread| thread.read(cx).record().archived_at.is_some());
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

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kg_domain::{
    EventKind, Grid, MessageOrigin, OpError, OpResult, SelectMode, ThreadId, ThreadOp, ThreadStatus,
};
use kg_terminal::{ExitState, Launch, Terminal, View};

use crate::common::missing;
use crate::host::database::Result;
use crate::workspace::{WorkspaceCx, WorkspaceHandle};
use crate::{Workspace, WorkspaceEvent};

use super::agent;
use super::conversation::Start;
use super::resolve_program;
use super::run_state::{Run, Shown};
use super::status::{record_start_failure, status};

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
    Running(Arc<Grid>),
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
    if !matches!(terminal.poll_exit(), ExitState::Running) {
        return Readiness::Exited;
    }
    Readiness::Running(terminal.view().grid_arc())
}

pub(crate) async fn ready(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
    let stops = handle.update(|workspace, _| workspace.run_mut(id).stops)?;
    let runtime = handle.runtime()?;
    let start = runtime.now();
    let deadline = start + READY_DEADLINE;
    let mut last: Option<Arc<Grid>> = None;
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
        let changed = match &last {
            Some(seen) => !Arc::ptr_eq(seen, &grid) && **seen != *grid,
            None => shows_output,
        };
        if changed {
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
    submit_in(handle, id, text, false)
        .await?
        .ok_or_else(|| OpError::Invalid("the thread is busy".into()))
}

async fn submit_in(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: &str,
    idle_only: bool,
) -> Result<Option<String>> {
    let Some((typed, written)) = handle.update(|workspace, _cx| {
        if idle_only && super::send::busy(workspace, id) {
            return Ok(None);
        }
        match workspace.shown(id) {
            Some(Shown::Running(terminal)) => terminal
                .submit(text)
                .map_err(|error| refused(&error))
                .map(Some),
            Some(Shown::Ended(_)) => Err(OpError::Invalid("the program has ended".into())),
            None => {
                let archived = WorkspaceCx::thread(workspace, id, |thread| {
                    thread.record().archived_at.is_some()
                })
                .unwrap_or(false);
                Err(no_screen(id, archived))
            }
        }
    })??
    else {
        return Ok(None);
    };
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
    Ok(Some(typed))
}

async fn finish_send(
    handle: &WorkspaceHandle,
    id: ThreadId,
    typed: String,
    origin: Option<MessageOrigin>,
) -> Result<()> {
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
    Ok(())
}

pub(crate) async fn send(
    handle: &WorkspaceHandle,
    id: ThreadId,
    text: &str,
    origin: Option<MessageOrigin>,
) -> Result<OpResult> {
    let typed = submit(handle, &id, text).await?;
    finish_send(handle, id, typed, origin).await?;
    Ok(OpResult::Done)
}

pub(crate) async fn send_if_idle(
    handle: &WorkspaceHandle,
    id: ThreadId,
    text: &str,
    origin: Option<MessageOrigin>,
) -> Result<Option<OpResult>> {
    let Some(typed) = submit_in(handle, &id, text, true).await? else {
        return Ok(None);
    };
    finish_send(handle, id, typed, origin).await?;
    Ok(Some(OpResult::Done))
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
        ) => screen_result(view, scrollback, lines),
        _ => Err(std::io::Error::other("not a terminal operation")),
    }
}

fn screen_result(view: &View, scrollback: bool, lines: Option<u32>) -> std::io::Result<OpResult> {
    if let Some(count) = lines {
        if !scrollback {
            return Err(std::io::Error::other("--lines needs --scrollback"));
        }
        if !(1..=10_000).contains(&count) {
            return Err(std::io::Error::other("--lines must be from 1 to 10000"));
        }
        return Ok(OpResult::Screen(view.transcript_lines(count as usize)));
    }
    Ok(OpResult::Screen(if scrollback {
        view.transcript()
    } else {
        view.screen()
    }))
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
    pub fn grid(&self, id: &ThreadId, terminal: Option<u32>) -> Option<std::sync::Arc<Grid>> {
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

mod exit {
    use kg_domain::{OpResult, ThreadId};
    use kg_terminal::Exit;

    use crate::host::database::Result;
    use crate::thread::finish::{ended, exit_end, stopped};
    use crate::workspace::WorkspaceHandle;

    use super::screen::keep_screen;

    pub(crate) async fn exited(
        handle: &WorkspaceHandle,
        id: ThreadId,
        exit: Exit,
    ) -> Result<OpResult> {
        let reason = handle.update(|workspace, _| {
            workspace.runs.get_mut(&id).and_then(|run| {
                run.exiting = false;
                run.stopping.take()
            })
        })?;
        handle.update(|workspace, cx| keep_screen(workspace, &id, cx))?;
        let end = match reason {
            Some(reason) => stopped(reason),
            None => exit_end(Some(exit), None),
        };
        ended(handle, id, end).await
    }
}

mod host {
    use std::time::Duration;

    use kg_terminal::View;

    use crate::workspace::WorkspaceHandle;

    pub(crate) const EXIT_RECHECK: Duration = Duration::from_millis(50);
    pub(in crate::thread) const COLS: u16 = 80;
    pub(in crate::thread) const ROWS: u16 = 24;

    pub(in crate::thread) fn wake_sender(
        handle: &WorkspaceHandle,
    ) -> Option<async_channel::Sender<()>> {
        handle.read(|workspace, _| workspace.watch.tx.clone()).ok()
    }

    pub(crate) fn wake_on(view: &View, wake: async_channel::Sender<()>) {
        view.on_wake(move || {
            let _ = wake.try_send(());
        });
    }

    #[cfg(not(unix))]
    pub(in crate::thread) fn utf8_locale() -> Option<String> {
        None
    }

    #[cfg(unix)]
    pub(in crate::thread) fn utf8_locale() -> Option<String> {
        static INSTALLED: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        if ["LC_ALL", "LC_CTYPE", "LANG"]
            .iter()
            .any(|key| std::env::var(key).is_ok_and(|value| is_utf8(&value)))
        {
            return None;
        }
        INSTALLED.get_or_init(installed_utf8_locale).clone()
    }

    #[expect(
        clippy::disallowed_types,
        reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
    )]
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
}

mod screen {
    use std::collections::HashMap;
    use std::time::{Duration, Instant};

    use kg_domain::{EventKind, ThreadId, TurnOutcome};
    use kg_terminal::{ExitState, Finished};

    use crate::workspace::{Request, WorkspaceCx};
    use crate::{Workspace, WorkspaceEvent};

    use super::host::EXIT_RECHECK;
    use super::turn::{Spin, follow, screen_hash, waiting};
    use crate::thread::run_state::{Run, Shown};
    use crate::workspace::WorkspaceHandle;

    const STREAM_TICK: Duration = Duration::from_millis(33);
    const DEADLINE_SLACK: Duration = Duration::from_millis(1);

    pub(super) async fn persist(
        handle: &WorkspaceHandle,
        keep: Vec<(ThreadId, u64, Finished)>,
    ) -> bool {
        if keep.is_empty() {
            return false;
        }
        let Ok(runtime) = handle.runtime() else {
            return true;
        };
        let mut failed = false;
        for (id, seq, finished) in keep {
            handle.hold(crate::workspace::Hold::Screen).await;
            let snapshot = runtime.spawn_blocking(move || finished.snapshot()).await;
            let Ok(database) = handle.update(|workspace, _| workspace.database.clone()) else {
                failed = true;
                break;
            };
            let loss = crate::end::Loss::from_kept(snapshot.screen_kept, snapshot.history_dropped);
            let row = kg_store::ScreenRow {
                thread_id: id.clone(),
                started_seq: seq,
                cols: snapshot.cols,
                rows: snapshot.rows,
                replay: snapshot.replay,
                history_dropped: snapshot.history_dropped,
                screen_kept: snapshot.screen_kept,
            };
            match database.call(move |store| store.put_screen(&row)).await {
                Ok(true) => {
                    let _ = handle.update(|workspace, cx| {
                        let remembered = remember(workspace, &id, seq, loss);
                        mark_saved(workspace, &id, seq);
                        if remembered {
                            workspace.changed(cx);
                        } else {
                            workspace.touch();
                        }
                    });
                }
                Ok(false) => {
                    let _ = handle.update(|workspace, _| {
                        mark_saved(workspace, &id, seq);
                        workspace.touch();
                    });
                }
                Err(error) => {
                    failed = true;
                    crate::log::error(format_args!("could not keep the screen: {error}"));
                }
            }
        }
        failed
    }

    fn mark_saved(workspace: &mut Workspace, id: &ThreadId, seq: u64) {
        if let Some(run) = workspace.runs.get_mut(id)
            && run.started_seq == Some(seq)
        {
            run.saved = true;
        }
    }

    pub(crate) fn remember(
        workspace: &mut Workspace,
        id: &ThreadId,
        seq: u64,
        loss: Option<crate::end::Loss>,
    ) -> bool {
        let Some(run) = workspace.runs.get_mut(id) else {
            return false;
        };
        if run.started_seq != Some(seq) {
            return false;
        }
        run.loss = loss;
        true
    }
    type EndedRun = (ThreadId, kg_terminal::Exit);
    type WaitedRun = (ThreadId, Option<(TurnOutcome, Option<String>)>);

    type ScreenKey = (ThreadId, Option<u32>);

    struct ScreenThrottle<'a> {
        last: &'a mut HashMap<ScreenKey, Instant>,
        now: Instant,
        hold: Option<Instant>,
    }

    impl ScreenThrottle<'_> {
        fn announce(&mut self, key: &ScreenKey) -> bool {
            let Some(&at) = self.last.get(key) else {
                return true;
            };
            let next = at + STREAM_TICK;
            if self.now >= next {
                return true;
            }
            self.hold = Some(self.hold.map_or(next, |current| current.min(next)));
            false
        }

        fn emitted(&mut self, key: ScreenKey) {
            self.last.insert(key, self.now);
        }
    }

    #[derive(Default)]
    struct Pass {
        started: Vec<ThreadId>,
        waited: Vec<WaitedRun>,
        keep: Vec<(ThreadId, u64, Finished)>,
        ended: Vec<EndedRun>,
        following: bool,
        next: Option<Instant>,
    }

    impl Pass {
        fn wake_at(&mut self, at: Instant) {
            self.next = Some(self.next.map_or(at, |current| current.min(at)));
        }

        fn run(
            &mut self,
            workspace: &mut Workspace,
            id: &ThreadId,
            run: &Run,
            throttle: &mut ScreenThrottle<'_>,
            cx: &mut WorkspaceCx,
        ) {
            let Some(shown) = &run.shown else {
                return;
            };
            let now = throttle.now;
            let key = (id.clone(), None);
            let announce = throttle.announce(&key);
            let terminal = match shown {
                Shown::Running(terminal) => terminal,
                Shown::Ended(finished) => {
                    let follows = if announce {
                        let (changed, follows) = finished.poll();
                        if changed {
                            cx.emit(WorkspaceEvent::Screen(id.clone(), None));
                            throttle.emitted(key);
                        }
                        follows
                    } else {
                        !finished.settled()
                    };
                    self.following |= follows;
                    if finished.settled()
                        && let Some(seq) = run.unsaved()
                    {
                        self.following = true;
                        self.keep.push((id.clone(), seq, finished.clone()));
                    }
                    return;
                }
            };
            self.following = true;
            let changed = if announce {
                let changed = terminal.view().take_changed();
                if changed {
                    cx.emit(WorkspaceEvent::Screen(id.clone(), None));
                    throttle.emitted(key);
                }
                changed
            } else {
                false
            };
            let updated = WorkspaceCx::thread_mut(workspace, id, |thread| {
                let spin = follow(
                    thread,
                    terminal.title().as_deref(),
                    changed,
                    || {
                        let grid = terminal.view().grid_arc();
                        screen_hash(&grid)
                    },
                    now,
                );
                (spin, thread.turn.deadline())
            });
            if let Some((spin, deadline)) = updated {
                match spin {
                    Some(Spin::Opened) => {
                        workspace.emit_changed(cx);
                        self.started.push(id.clone());
                    }
                    Some(Spin::Resumed) => workspace.emit_changed(cx),
                    Some(Spin::Closed) => {
                        self.waited
                            .push((id.clone(), super::turn::ended(run.stopping)));
                    }
                    None => {}
                }
                if let Some(at) = deadline {
                    self.wake_at(at);
                }
            }
            if !run.exiting {
                match terminal.poll_exit() {
                    ExitState::Exited(exit) => self.ended.push((id.clone(), exit)),
                    ExitState::Draining => self.wake_at(now + EXIT_RECHECK),
                    ExitState::Running => {}
                }
            }
        }
    }

    fn watch_pass(
        workspace: &mut Workspace,
        last_screen: &mut HashMap<ScreenKey, Instant>,
        cx: &mut WorkspaceCx,
    ) -> (Pass, Option<Instant>) {
        #[cfg(any(test, feature = "test"))]
        {
            workspace.watch.ticks += 1;
        }
        let now = workspace.runtime.now();
        let mut pass = Pass::default();
        let runs = std::mem::take(&mut workspace.runs);
        let hold = {
            let mut throttle = ScreenThrottle {
                last: last_screen,
                now,
                hold: None,
            };
            for (id, run) in &runs {
                pass.run(workspace, id, run, &mut throttle, cx);
            }
            workspace.runs = runs;
            for (id, _) in &pass.ended {
                workspace.run_mut(id).exiting = true;
            }
            let (extra, recheck) = poll_extras(workspace, cx, &mut throttle);
            pass.following |= extra;
            if let Some(at) = recheck {
                pass.wake_at(at);
            }
            throttle.hold
        };
        last_screen.retain(|(id, number), _| match workspace.runs.get(id) {
            Some(run) => match number {
                None => run.shown.is_some(),
                Some(number) => run.extras.open.iter().any(|(open, _)| open == number),
            },
            None => false,
        });
        workspace.watching = pass.following;
        (pass, hold)
    }

    async fn settle(handle: &WorkspaceHandle, pass: Pass) -> bool {
        let Pass {
            started,
            waited,
            keep,
            ended,
            ..
        } = pass;
        for id in started {
            if let Err(error) = handle.events(id, vec![EventKind::TurnStarted]).await {
                crate::log::error(format_args!(
                    "could not record that a turn started: {error}"
                ));
            }
        }
        for (id, turn) in waited {
            if let Err(error) = waiting(handle, id, turn).await {
                crate::log::error(format_args!(
                    "could not record that a thread is waiting: {error}"
                ));
            }
        }
        let failed = persist(handle, keep).await;
        for (thread_id, exit) in ended {
            let submitted =
                handle.update(|workspace, _| workspace.submit(Request::Exited { thread_id, exit }));
            if let Ok(submitted) = submitted
                && let Err(error) = submitted.await
            {
                crate::log::error(format_args!(
                    "could not record how a program ended: {error}"
                ));
            }
        }
        failed
    }

    fn watch(wake: async_channel::Receiver<()>, cx: &mut WorkspaceCx) {
        cx.spawn(move |handle| async move {
            let Ok(runtime) = handle.runtime() else {
                return;
            };
            let mut last_screen: HashMap<ScreenKey, Instant> = HashMap::new();
            loop {
                let Ok((pass, hold_until, idle)) = handle.update(|workspace, cx| {
                    let (pass, hold) = watch_pass(workspace, &mut last_screen, cx);
                    let idle = !workspace.watching;
                    (pass, hold, idle)
                }) else {
                    break;
                };
                let worked = !pass.started.is_empty()
                    || !pass.waited.is_empty()
                    || !pass.keep.is_empty()
                    || !pass.ended.is_empty();
                let deadline = pass.next;
                let retry = settle(&handle, pass).await;
                if idle {
                    break;
                }
                if worked && !retry {
                    continue;
                }
                let retry_at = retry.then(|| runtime.now() + STREAM_TICK);
                let wait_at = [deadline, hold_until, retry_at].into_iter().flatten().min();
                if let Some(at) = wait_at {
                    let now = runtime.now();
                    let delay = at.saturating_duration_since(now) + DEADLINE_SLACK;
                    if !delay.is_zero() {
                        let timer = runtime.timer(delay);
                        let receive = wake.recv();
                        futures::pin_mut!(timer, receive);
                        let _ = futures::future::select(receive, timer).await;
                    }
                } else if wake.recv().await.is_err() {
                    break;
                }
            }
        });
    }

    pub(super) fn keep_screen(workspace: &mut Workspace, id: &ThreadId, cx: &mut WorkspaceCx) {
        let run = workspace.run_mut(id);
        if let Some(Shown::Running(terminal)) = run.shown.take() {
            run.shown = Some(Shown::Ended(terminal.finish()));
        }
        cx.emit(WorkspaceEvent::Screen(id.clone(), None));
        follow_terminals(workspace, cx);
    }

    pub(crate) fn follow_terminals(workspace: &mut Workspace, cx: &mut WorkspaceCx) {
        if workspace.watching {
            workspace.watch.wake();
        } else {
            workspace.watching = true;
            let wake = workspace.watch.rx.clone();
            watch(wake, cx);
        }
    }

    fn after_exit(exit: ExitState, now: Instant) -> (bool, Option<Instant>) {
        match exit {
            ExitState::Exited(_) => (false, None),
            ExitState::Draining => (true, Some(now + EXIT_RECHECK)),
            ExitState::Running => (true, None),
        }
    }

    fn poll_extras(
        workspace: &mut Workspace,
        cx: &mut WorkspaceCx,
        throttle: &mut ScreenThrottle<'_>,
    ) -> (bool, Option<Instant>) {
        let now = throttle.now;
        let mut closed = false;
        let mut recheck: Option<Instant> = None;
        for (id, run) in &mut workspace.runs {
            run.extras.open.retain(|(number, terminal)| {
                let key = (id.clone(), Some(*number));
                if throttle.announce(&key) && terminal.view().take_changed() {
                    cx.emit(WorkspaceEvent::Screen(id.clone(), Some(*number)));
                    throttle.emitted(key);
                }
                let (open, at) = after_exit(terminal.poll_exit(), now);
                if let Some(at) = at {
                    recheck = Some(recheck.map_or(at, |current: Instant| current.min(at)));
                }
                closed |= !open;
                open
            });
        }
        if closed {
            workspace.emit_changed(cx);
        }
        let following = workspace
            .runs
            .values()
            .any(|run| !run.extras.open.is_empty());
        (following, recheck)
    }

    #[cfg(test)]
    mod tests {
        use super::{STREAM_TICK, ScreenThrottle, after_exit};
        use kg_domain::ThreadId;
        use kg_terminal::{Exit, ExitState};
        use std::collections::HashMap;
        use std::time::Instant;

        #[test]
        fn an_extra_program_that_exits_with_its_pty_still_open_rechecks() {
            let now = Instant::now();
            assert_eq!(
                after_exit(ExitState::Draining, now),
                (true, Some(now + super::EXIT_RECHECK))
            );
            assert_eq!(after_exit(ExitState::Running, now), (true, None));
            assert_eq!(
                after_exit(ExitState::Exited(Exit::Code(0)), now),
                (false, None)
            );
        }

        #[test]
        fn one_terminals_stream_rate_does_not_hold_back_another() {
            let start = Instant::now();
            let mut last = HashMap::new();
            let a = (ThreadId("thr_a".into()), None);
            let b = (ThreadId("thr_b".into()), None);
            {
                let mut throttle = ScreenThrottle {
                    last: &mut last,
                    now: start,
                    hold: None,
                };
                assert!(throttle.announce(&a));
                throttle.emitted(a.clone());
            }
            let mut throttle = ScreenThrottle {
                last: &mut last,
                now: start + STREAM_TICK / 2,
                hold: None,
            };
            assert!(!throttle.announce(&a));
            assert!(throttle.announce(&b));
            assert_eq!(throttle.hold, Some(start + STREAM_TICK));
        }
    }
}

mod turn {
    use std::hash::{Hash, Hasher};
    use std::path::Path;
    use std::time::Instant;

    use kg_domain::Grid;
    use kg_domain::{EventKind, KNOWN_PROGRAMS, OpResult, ThreadId, TurnOp, TurnOutcome};

    use crate::host::database::Result;
    use crate::thread::StopReason;
    use crate::thread::turn_state::{Change, Signal, Source, TurnState};
    use crate::workspace::{WorkspaceCx, WorkspaceHandle};
    use crate::{Thread, Workspace, WorkspaceEvent};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Spin {
        Opened,
        Resumed,
        Closed,
    }

    pub(crate) fn follow(
        thread: &mut Thread,
        title: Option<&str>,
        changed: bool,
        screen: impl FnOnce() -> u64,
        now: Instant,
    ) -> Option<Spin> {
        let busy_before = thread.busy;
        let mut change = None;
        if changed {
            let signal = if thread.turn.wants_text() {
                Signal::Screen(screen())
            } else {
                Signal::Output
            };
            change = step(thread, signal, now).or(change);
        }
        let title = Signal::Title {
            busy: title.is_some_and(busy),
        };
        change = step(thread, title, now).or(change);
        change = step(thread, Signal::Tick, now).or(change);
        match change {
            Some(Change::Opened) => Some(Spin::Opened),
            Some(Change::Closed) => Some(Spin::Closed),
            None if thread.busy != busy_before => Some(Spin::Resumed),
            None => None,
        }
    }

    pub(crate) fn screen_hash(grid: &Grid) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for line in &grid.lines {
            let end = line
                .iter()
                .rposition(|cell| !cell.c.is_whitespace())
                .map_or(0, |index| index + 1);
            end.hash(&mut hasher);
            for cell in &line[..end] {
                cell.c.hash(&mut hasher);
            }
        }
        hasher.finish()
    }

    pub(crate) async fn hook(handle: &WorkspaceHandle, op: TurnOp) -> Result<OpResult> {
        let (id, signal) = match op {
            TurnOp::Start { id } => (id, Signal::HookStart),
            TurnOp::End { id } => (id, Signal::HookEnd),
        };
        let now = handle.runtime()?.now();
        let change = handle.update_thread(&id, |thread| {
            if thread.record.link != kg_domain::Link::Terminal {
                return None;
            }
            if signal == Signal::HookStart && !thread.running() {
                return None;
            }
            step(thread, signal, now)
        })?;
        handle.wake_watch()?;
        match change {
            Some(Change::Opened) => {
                handle.events(id, vec![EventKind::TurnStarted]).await?;
            }
            Some(Change::Closed) => {
                let turn = handle.update(|workspace, _| ended_turn(workspace, &id))?;
                waiting(handle, id, turn).await?;
            }
            None => {}
        }
        Ok(OpResult::Done)
    }

    fn step(thread: &mut Thread, signal: Signal, now: Instant) -> Option<Change> {
        let change = thread.turn.apply(signal, now);
        thread.busy = thread.turn.open();
        change
    }

    pub(crate) fn begin_run(
        workspace: &mut Workspace,
        id: &ThreadId,
        source: Source,
        _cx: &mut WorkspaceCx,
    ) {
        if WorkspaceCx::thread_mut(workspace, id, |thread| {
            thread.turn = TurnState::new(source);
            thread.busy = false;
        })
        .is_none()
        {
            return;
        }
        workspace.watch.wake();
        workspace.run_mut(id).stopping = None;
    }

    pub(crate) fn note_submit(
        workspace: &mut Workspace,
        id: &ThreadId,
        now: Instant,
        _cx: &mut WorkspaceCx,
    ) {
        let Some(provider) =
            WorkspaceCx::thread(workspace, id, |thread| thread.record.provider.clone())
        else {
            return;
        };
        if !known_agent(&provider) {
            return;
        }
        let screen = workspace
            .shown(id)
            .and_then(|shown| shown.running())
            .map_or(0, |terminal| {
                let grid = terminal.view().grid_arc();
                screen_hash(&grid)
            });
        WorkspaceCx::thread_mut(workspace, id, |thread| {
            thread.turn.apply(Signal::Submit { screen }, now);
        });
        workspace.watch.wake();
    }

    fn known_agent(provider: &str) -> bool {
        let Ok((name, _)) = kg_domain::split_program(provider) else {
            return false;
        };
        Path::new(&name)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| KNOWN_PROGRAMS.iter().any(|(known, _)| *known == stem))
    }

    pub(crate) fn busy(title: &str) -> bool {
        title
            .chars()
            .next()
            .is_some_and(|first| matches!(first, '\u{2800}'..='\u{28FF}' | '\u{25D0}'..='\u{25D3}'))
    }

    pub(super) fn ended_turn(
        workspace: &Workspace,
        id: &ThreadId,
    ) -> Option<(TurnOutcome, Option<String>)> {
        ended(workspace.runs.get(id).and_then(|run| run.stopping))
    }

    pub(super) fn ended(stopping: Option<StopReason>) -> Option<(TurnOutcome, Option<String>)> {
        let outcome = match stopping {
            Some(StopReason::Quit) => return None,
            Some(StopReason::Stop) => TurnOutcome::Interrupted,
            None => TurnOutcome::Completed,
        };
        Some((outcome, None))
    }

    pub(crate) async fn waiting(
        handle: &WorkspaceHandle,
        id: ThreadId,
        turn: Option<(TurnOutcome, Option<String>)>,
    ) -> Result<()> {
        done(handle, &id).await?;
        let mut kinds = vec![EventKind::Waiting];
        if let Some((outcome, error)) = turn {
            kinds.insert(0, EventKind::TurnEnded { outcome, error });
        }
        handle.events(id.clone(), kinds).await?;
        handle.update(|_, cx| {
            cx.emit(WorkspaceEvent::Notice(
                id.clone(),
                kg_domain::NotifyReason::TurnEnded,
            ));
            cx.emit(WorkspaceEvent::Waiting(id));
        })?;
        Ok(())
    }

    pub(crate) async fn done(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
        let database = handle.database()?;
        let saved = id.clone();
        database.call(move |store| store.mark_done(&saved)).await?;
        handle.update_thread(id, |thread| {
            thread.record.mark = kg_domain::ThreadMark::Done;
        })?;
        handle.update(|workspace, cx| {
            cx.emit(WorkspaceEvent::Finished(id.clone()));
            workspace.changed(cx);
        })?;
        Ok(())
    }
}

use std::ffi::OsString;
use std::time::Instant;

use gpui::{AsyncApp, Context, WeakEntity};
use kg_domain::{EnvironmentStatus, ExtraTerminal, OpError, OpResult, TerminalOp, ThreadId};
use kg_terminal::{Launch, Terminal, View};

use crate::host::database::Result;
use crate::workspace::{closed, missing};
use crate::{Workspace, WorkspaceEvent};

pub(crate) const MAX_EXTRA_TERMINALS: usize = 8;

/// The shells a person opened beside one thread's program. `last` only grows, so a number is never reused.
#[derive(Default)]
pub(crate) struct Extras {
    pub(super) open: Vec<(u32, Terminal)>,
    last: u32,
}

pub(super) async fn run(
    this: &WeakEntity<Workspace>,
    op: TerminalOp,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    match op {
        TerminalOp::New { id } => open(this, id, cx).await,
        TerminalOp::List { id } => this
            .update(cx, |workspace, _| {
                workspace
                    .threads
                    .contains_key(&id)
                    .then(|| OpResult::Terminals(workspace.extras(&id)))
                    .ok_or_else(|| missing("thread", &id))
            })
            .map_err(closed)?,
        TerminalOp::Close { id, number } => this
            .update(cx, |workspace, cx| {
                let open = &mut workspace
                    .runs
                    .get_mut(&id)
                    .ok_or_else(|| missing("terminal", &number))?
                    .extras
                    .open;
                let index = open
                    .iter()
                    .position(|(n, _)| *n == number)
                    .ok_or_else(|| missing("terminal", &number))?;
                open.remove(index);
                cx.emit(WorkspaceEvent::Changed);
                Ok(OpResult::Done)
            })
            .map_err(closed)?,
    }
}

async fn open(this: &WeakEntity<Workspace>, id: ThreadId, cx: &mut AsyncApp) -> Result<OpResult> {
    let thread = super::thread(this, &id, cx)?;
    let record = thread.read_with(cx, |thread, _| thread.record.clone());
    if record.archived_at.is_some() {
        return Err(OpError::Invalid(
            "restore the thread before opening a terminal".into(),
        ));
    }
    let (folder, size, open_count) = this
        .update(cx, |workspace, cx| {
            let folder = record
                .environment_id
                .as_ref()
                .and_then(|id| workspace.environments.get(id))
                .map(|environment| environment.read(cx).record.clone())
                .filter(|environment| environment.status == EnvironmentStatus::Ready)
                .map(|environment| environment.path);
            let run = workspace.runs.get(&id);
            (
                folder,
                run.and_then(|run| run.size),
                run.map_or(0, |run| run.extras.open.len()),
            )
        })
        .map_err(closed)?;
    if open_count >= MAX_EXTRA_TERMINALS {
        return Err(OpError::Invalid(format!(
            "this thread already has {MAX_EXTRA_TERMINALS} extra terminals open"
        )));
    }
    let folder = folder.ok_or_else(|| OpError::Invalid("its folder is not ready".into()))?;
    let shell = crate::host::program::login_shell(
        crate::host::program::program_environment_of(this, cx).as_ref(),
    );
    let mut env = super::agent::variables(this, &record, cx).await?;
    let runtime = crate::workspace::runtime(this, cx)?;
    if let Some(locale) = runtime.spawn_blocking(super::terminal::utf8_locale).await {
        env.push(("LANG".into(), locale.into()));
    }
    let args: Vec<OsString> = if cfg!(windows) {
        Vec::new()
    } else {
        vec!["-l".into()]
    };
    let (cols, rows) = size.unwrap_or((super::terminal::COLS, super::terminal::ROWS));
    let wake = super::terminal::wake_sender(this, cx);
    let terminal = Terminal::spawn(
        Launch {
            program: shell,
            args,
            cwd: Some(folder),
            env,
        },
        cols,
        rows,
    )
    .map_err(|error| OpError::Failed(error.to_string()))?;
    if let Some(wake) = wake {
        super::terminal::wake_on(terminal.view(), wake);
    }
    this.update(cx, |workspace, cx| {
        let extras = &mut workspace.run_mut(&id).extras;
        extras.last += 1;
        let number = extras.last;
        extras.open.push((number, terminal));
        super::terminal::follow_terminals(workspace, cx);
        cx.emit(WorkspaceEvent::Changed);
        OpResult::Terminals(vec![ExtraTerminal {
            number,
            title: None,
        }])
    })
    .map_err(closed)
}

impl Workspace {
    /// The thread's extra terminals, oldest first.
    #[must_use]
    pub fn extras(&self, id: &ThreadId) -> Vec<ExtraTerminal> {
        self.runs
            .get(id)
            .into_iter()
            .flat_map(|run| &run.extras.open)
            .map(|(number, terminal)| ExtraTerminal {
                number: *number,
                title: terminal.title(),
            })
            .collect()
    }
}

pub(crate) fn find<'a>(
    workspace: &'a Workspace,
    id: &ThreadId,
    number: u32,
) -> Option<&'a Terminal> {
    workspace
        .runs
        .get(id)?
        .extras
        .open
        .iter()
        .find_map(|(n, terminal)| (*n == number).then_some(terminal))
}

pub(super) async fn links(
    this: &WeakEntity<Workspace>,
    id: ThreadId,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let terminals = this
        .update(cx, |workspace, _| {
            if !workspace.threads.contains_key(&id) {
                return Err(missing("thread", &id));
            }
            let program = workspace.shown(&id).map(|shown| shown.view().clone());
            let extras = workspace.runs.get(&id).into_iter().flat_map(|run| {
                run.extras
                    .open
                    .iter()
                    .map(|(_, terminal)| terminal.view().clone())
            });
            Ok(program.into_iter().chain(extras).collect::<Vec<View>>())
        })
        .map_err(closed)??;
    let runtime = crate::workspace::runtime(this, cx)?;
    let found = runtime
        .spawn_blocking(move || {
            let mut all: Vec<String> = Vec::new();
            for kept in terminals.iter().map(View::kept) {
                for line in &kept.lines {
                    all.extend(
                        kg_terminal::links(&line.text)
                            .into_iter()
                            .map(|range| line.text[range].to_owned()),
                    );
                }
            }
            // Newest first keeps each link at its last place; the order is turned back after.
            let mut seen = std::collections::HashSet::new();
            let mut found: Vec<String> = all
                .into_iter()
                .rev()
                .filter(|link| seen.insert(link.clone()))
                .collect();
            found.reverse();
            found
        })
        .await;
    Ok(OpResult::Links(found))
}

fn after_exit(
    exit: Option<kg_terminal::Exit>,
    exited: bool,
    now: Instant,
) -> (bool, Option<Instant>) {
    match exit {
        Some(_) => (false, None),
        None => (true, exited.then_some(now + super::terminal::EXIT_RECHECK)),
    }
}

pub(super) fn poll(
    workspace: &mut Workspace,
    cx: &mut Context<Workspace>,
    announce: bool,
    now: Instant,
) -> (bool, bool, Option<Instant>) {
    let mut closed = false;
    let mut changed = false;
    let mut recheck = None;
    for (id, run) in &mut workspace.runs {
        run.extras.open.retain(|(number, terminal)| {
            if announce && terminal.view().take_changed() {
                cx.emit(WorkspaceEvent::Screen(id.clone(), Some(*number)));
                changed = true;
            }
            let (open, at) = after_exit(terminal.exit(), terminal.exited(), now);
            if let Some(at) = at {
                recheck = Some(recheck.map_or(at, |current: Instant| current.min(at)));
            }
            closed |= !open;
            open
        });
    }
    if closed {
        cx.emit(WorkspaceEvent::Changed);
    }
    let following = workspace
        .runs
        .values()
        .any(|run| !run.extras.open.is_empty());
    (following, changed, recheck)
}

#[cfg(test)]
mod tests {
    use super::after_exit;
    use kg_terminal::Exit;
    use std::time::Instant;

    #[test]
    fn an_extra_program_that_exits_with_its_pty_still_open_rechecks() {
        let now = Instant::now();
        assert_eq!(
            after_exit(None, true, now),
            (true, Some(now + super::super::terminal::EXIT_RECHECK))
        );
        assert_eq!(after_exit(None, false, now), (true, None));
        assert_eq!(after_exit(Some(Exit::Code(0)), true, now), (false, None));
    }
}

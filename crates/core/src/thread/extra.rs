use std::ffi::OsString;

use kg_domain::{EnvironmentStatus, ExtraTerminal, OpError, OpResult, TerminalOp, ThreadId};
use kg_terminal::{Launch, Terminal, View};

use crate::common::missing;
use crate::host::database::Result;
use crate::workspace::WorkspaceHandle;
use crate::{Workspace, WorkspaceEvent};

pub(crate) const MAX_EXTRA_TERMINALS: usize = 8;

pub(super) async fn run(handle: &WorkspaceHandle, op: TerminalOp) -> Result<OpResult> {
    match op {
        TerminalOp::New { id } => open(handle, id).await,
        TerminalOp::List { id } => handle.update(|workspace, _| {
            workspace
                .threads
                .contains_key(&id)
                .then(|| OpResult::Terminals(workspace.extras(&id)))
                .ok_or_else(|| missing("thread", &id))
        })?,
        TerminalOp::Close { id, number } => handle.update(|workspace, cx| {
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
        })?,
    }
}

async fn open(handle: &WorkspaceHandle, id: ThreadId) -> Result<OpResult> {
    let thread = handle.thread(&id)?;
    let record = handle.read_entity(&thread, |thread, _| thread.record.clone());
    if record.archived_at.is_some() {
        return Err(OpError::Invalid(
            "restore the thread before opening a terminal".into(),
        ));
    }
    let (folder, size, open_count) = handle.update(|workspace, cx| {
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
    })?;
    if open_count >= MAX_EXTRA_TERMINALS {
        return Err(OpError::Invalid(format!(
            "this thread already has {MAX_EXTRA_TERMINALS} extra terminals open"
        )));
    }
    let folder = folder.ok_or_else(|| OpError::Invalid("its folder is not ready".into()))?;
    let shell = crate::host::program::login_shell(handle.program_environment().as_ref());
    let mut env = super::agent::variables(handle, &record).await?;
    let runtime = handle.runtime()?;
    if let Some(locale) = runtime.spawn_blocking(super::terminal::utf8_locale).await {
        env.push(("LANG".into(), locale.into()));
    }
    let args: Vec<OsString> = if cfg!(windows) {
        Vec::new()
    } else {
        vec!["-l".into()]
    };
    let (cols, rows) = size.unwrap_or((super::terminal::COLS, super::terminal::ROWS));
    let wake = super::terminal::wake_sender(handle);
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
    handle.update_cx(|workspace, cx| {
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

pub(super) async fn links(handle: &WorkspaceHandle, id: ThreadId) -> Result<OpResult> {
    let terminals = handle.update(|workspace, _| {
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
    })??;
    let runtime = handle.runtime()?;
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

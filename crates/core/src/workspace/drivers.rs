use std::path::Path;

use gpui::{App, AsyncApp, WeakEntity};
use kg_domain::{OpError, OpResult, UI_UNAVAILABLE};

use crate::common::closed;
use crate::dispatch::ui::{UiDispatch, UiJob};

use crate::host::database::Result;

use super::{PluginDispatch, Workspace};

impl Workspace {
    pub fn set_plugin_host(&mut self, dispatch: PluginDispatch) {
        self.plugins = Some(dispatch);
    }
    pub fn set_ui_driver(&mut self, dispatch: UiDispatch) {
        self.ui = Some(dispatch);
    }
    pub(crate) fn end_programs(&mut self) {
        self.touch();
        for run in self.runs.values_mut() {
            run.extras = crate::thread::Extras::default();
            run.shown = None;
            run.acp = None;
            run.acp_task = None;
        }
    }
    #[cfg(any(test, feature = "test"))]
    pub fn hold_screen_save(&mut self, hold: async_channel::Receiver<()>) {
        self.holds.insert(crate::workspace::Hold::Screen, hold);
    }
    #[cfg(any(test, feature = "test"))]
    pub fn hold_queue(&mut self, hold: async_channel::Receiver<()>) {
        self.holds.insert(crate::workspace::Hold::Queue, hold);
    }
    #[cfg(any(test, feature = "test"))]
    pub fn hold_archive(&mut self, hold: async_channel::Receiver<()>) {
        self.holds.insert(crate::workspace::Hold::Archive, hold);
    }
    #[cfg(any(test, feature = "test"))]
    pub fn hold_read(&mut self, hold: async_channel::Receiver<()>) {
        self.holds.insert(crate::workspace::Hold::Read, hold);
    }
    #[cfg(any(test, feature = "test"))]
    pub fn hold_vacuum(&mut self, hold: async_channel::Receiver<()>) {
        self.holds.insert(crate::workspace::Hold::Vacuum, hold);
    }
    #[must_use]
    pub fn running_programs(&self, cx: &App) -> usize {
        self.threads
            .values()
            .filter(|thread| thread.read(cx).running())
            .count()
    }

    /// Counts threads whose program title says it is busy with a reply.
    #[must_use]
    pub fn busy_threads(&self, cx: &App) -> usize {
        self.threads
            .values()
            .filter(|thread| thread.read(cx).busy())
            .count()
    }
    #[cfg(any(test, feature = "test"))]
    #[must_use]
    pub fn terminal_process_id(&self, id: &kg_domain::ThreadId) -> Option<u32> {
        match self.shown(id)? {
            crate::thread::Shown::Running(terminal) => Some(terminal.process_id()),
            crate::thread::Shown::Ended(_) => None,
        }
    }
    #[must_use]
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }
}

pub(crate) async fn drive(
    this: &WeakEntity<Workspace>,
    job: UiJob,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let driver = this
        .update(cx, |workspace, _| workspace.ui.clone())
        .map_err(closed)?;
    match driver {
        Some(driver) => cx.update(|cx| driver(job, cx)).await,
        None => match job {
            UiJob::Diff(_) => Err(OpError::NotFound("no open window".into())),
            _ => Err(OpError::Failed(UI_UNAVAILABLE.into())),
        },
    }
}

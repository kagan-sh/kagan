use std::path::PathBuf;

use gpui::{AsyncApp, WeakEntity};

use crate::host::program::{
    ProgramEnvironment, home_set as home_from_env, home_variable, user_home,
};
use crate::workspace::core::Workspace;

#[cfg(any(test, feature = "test"))]
pub(crate) fn program_environment_of(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
) -> Option<ProgramEnvironment> {
    this.read_with(cx, |workspace, _| workspace.program_environment.clone())
        .ok()
        .flatten()
}

#[cfg(not(any(test, feature = "test")))]
pub(crate) fn program_environment_of(
    _: &WeakEntity<Workspace>,
    _: &mut AsyncApp,
) -> Option<ProgramEnvironment> {
    None
}

pub(crate) fn program_home_of(this: &WeakEntity<Workspace>, cx: &mut AsyncApp) -> Option<PathBuf> {
    this.read_with(cx, |workspace, _| workspace.home_set(home_variable()))
        .ok()
        .flatten()
}

impl Workspace {
    /// Where a program keeps its files: a test's folder, else the folder `variable` names.
    #[cfg_attr(
        not(any(test, feature = "test")),
        expect(clippy::unused_self, reason = "only tests keep a folder per workspace")
    )]
    pub(crate) fn home_set(&self, variable: &'static str) -> Option<PathBuf> {
        #[cfg(any(test, feature = "test"))]
        if let Some(set) = self.homes.get(variable) {
            return Some(set.clone());
        }
        home_from_env(variable)
    }

    pub(crate) fn home(&self, variable: &'static str, folder: &str) -> Option<PathBuf> {
        self.home_set(variable)
            .or_else(|| user_home().map(|home| home.join(folder)))
    }
}

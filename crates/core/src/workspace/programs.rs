use std::path::PathBuf;

use super::Workspace;
use crate::host::program::{home_set, user_home};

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
        home_set(variable)
    }

    pub(crate) fn home(&self, variable: &'static str, folder: &str) -> Option<PathBuf> {
        self.home_set(variable)
            .or_else(|| user_home().map(|home| home.join(folder)))
    }
}

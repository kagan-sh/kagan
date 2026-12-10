//! Where a thread runs: the folder it names, the branch a worktree writes, and the kind in words.

use gpui_kit::{App, SharedString};
use kg_core::Workspace;
use kg_domain::{EnvironmentProvider, Thread};

pub(super) struct Place {
    provider: Option<EnvironmentProvider>,
    folder: SharedString,
    branch: Option<SharedString>,
}

impl Place {
    // A worktree's folder is named after its branch, so the branch is said once; a project folder
    // says its kind because the project's name is already beside it; a personal folder names itself.
    pub(super) fn words(&self) -> String {
        match self.provider {
            Some(EnvironmentProvider::Worktree) => {
                format!("worktree {}", self.branch.as_ref().unwrap_or(&self.folder))
            }
            Some(EnvironmentProvider::Personal) => self.folder.to_string(),
            _ => "project folder".to_owned(),
        }
    }

    pub(super) fn folder(&self) -> SharedString {
        self.folder.clone()
    }

    pub(super) fn branch(&self) -> Option<SharedString> {
        self.branch.clone()
    }
}

pub(super) fn of(thread: &Thread, cx: &App) -> Option<Place> {
    let workspace = Workspace::global(cx);
    let workspace = workspace.read(cx);
    let Some(id) = thread.environment_id.as_ref() else {
        let project = workspace.project(&thread.project_id)?;
        let path = &project.read(cx).record().path;
        return Some(Place {
            provider: None,
            folder: path.file_name()?.to_string_lossy().into_owned().into(),
            branch: None,
        });
    };
    let environment = workspace.environment(id)?;
    let environment = environment.read(cx).record();
    let folder = environment.path.file_name()?.to_string_lossy().into_owned();
    let branch = (environment.provider == EnvironmentProvider::Worktree)
        .then(|| environment.branch.clone().unwrap_or_else(|| folder.clone()));
    Some(Place {
        provider: Some(environment.provider),
        folder: folder.into(),
        branch: branch.map(Into::into),
    })
}

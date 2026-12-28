use std::ffi::OsString;
use std::path::{Path, PathBuf};

use kg_process::pathext;

use crate::host::program::locate;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum ResolveError {
    #[error("{0}")]
    Line(#[from] kg_domain::SplitProgramError),
    #[error("{0} has no ACP command")]
    NoCommand(String),
    #[error("program {0} was not found")]
    NotFound(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AcpForwardedOptions {
    pub(crate) permission_mode: Option<String>,
    pub(crate) isolation: Option<String>,
    pub(crate) add_dirs: Vec<String>,
}

impl AcpForwardedOptions {
    pub(crate) fn is_empty(&self) -> bool {
        self.permission_mode.is_none() && self.isolation.is_none() && self.add_dirs.is_empty()
    }
}

pub(crate) struct ResolvedProgram {
    pub(crate) path: PathBuf,
    pub(crate) args: Vec<OsString>,
    pub(crate) forwarded: AcpForwardedOptions,
    pub(crate) unmapped: Vec<String>,
}

/// The program named by `line`: words split on spaces, where single or double quotes keep spaces
/// together. A backslash is an ordinary character, so Windows paths work unquoted.
///
/// # Errors
///
/// The line is empty, a quote is unfinished, or the program is not on the login `PATH`.
pub(crate) fn resolve_program(
    line: &str,
    environment: Option<&crate::host::program::ProgramEnvironment>,
    home: Option<&Path>,
) -> std::result::Result<ResolvedProgram, ResolveError> {
    let (name, args) = kg_domain::split_program(line)?;
    let found = locate(
        Path::new(&name),
        crate::host::program::search_path(environment).as_deref(),
        pathext().as_deref(),
        home,
    )
    .ok_or(ResolveError::NotFound(name))?;
    Ok(ResolvedProgram {
        path: found,
        args: args.into_iter().map(OsString::from).collect(),
        forwarded: AcpForwardedOptions::default(),
        unmapped: Vec::new(),
    })
}

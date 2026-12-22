use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

#[derive(Clone, Copy)]
pub(crate) struct PtySize {
    pub(crate) rows: u16,
    pub(crate) cols: u16,
}

pub(crate) struct CommandBuilder {
    pub(super) program: OsString,
    pub(super) args: Vec<OsString>,
    pub(super) cwd: Option<PathBuf>,
    pub(super) env_remove: Vec<OsString>,
    pub(super) env: Vec<(OsString, OsString)>,
}

impl CommandBuilder {
    pub(crate) fn new(program: impl AsRef<OsStr>) -> Self {
        Self {
            program: program.as_ref().to_owned(),
            args: Vec::new(),
            cwd: None,
            env_remove: Vec::new(),
            env: Vec::new(),
        }
    }

    pub(crate) fn args<I, S>(&mut self, args: I)
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.args
            .extend(args.into_iter().map(|arg| arg.as_ref().to_owned()));
    }

    pub(crate) fn cwd(&mut self, dir: PathBuf) {
        self.cwd = Some(dir);
    }

    pub(crate) fn env(&mut self, key: impl AsRef<OsStr>, value: impl AsRef<OsStr>) {
        self.env
            .push((key.as_ref().to_owned(), value.as_ref().to_owned()));
    }

    pub(crate) fn env_remove(&mut self, key: impl AsRef<OsStr>) {
        self.env_remove.push(key.as_ref().to_owned());
    }
}

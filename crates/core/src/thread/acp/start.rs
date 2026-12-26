use std::ffi::OsString;
use std::path::PathBuf;

use kg_domain::ChatProtocol;

use crate::thread::program::AdapterRun;

use super::wire::McpServerStdio;

#[derive(Debug)]
pub(super) enum Opening {
    New,
    Load(kg_domain::Conversation),
    Fork {
        source: kg_domain::Conversation,
        cursor: Option<kg_domain::Cursor>,
    },
}

#[derive(Debug)]
pub(super) struct Session {
    pub(super) opening: Opening,
    pub(super) servers: Vec<McpServerStdio>,
    pub(super) note: Option<String>,
    pub(super) plugin: Option<PathBuf>,
    pub(super) allow_native_subagents: bool,
    pub(super) forwarded: crate::thread::AcpForwardedOptions,
}

pub(super) struct Launch {
    pub(super) program: PathBuf,
    pub(super) args: Vec<OsString>,
    pub(super) cwd: PathBuf,
    pub(super) env: Vec<(OsString, OsString)>,
    pub(super) session: Session,
    pub(super) protocol: ChatProtocol,
    pub(super) adapter: Option<AdapterRun>,
    pub(super) cli: PathBuf,
}

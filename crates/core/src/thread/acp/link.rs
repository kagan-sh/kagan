use kg_domain::{Attachment, Conversation, Cursor};

use super::map;
use super::wire::ContentBlock;
use crate::runtime::RuntimeTask;
use crate::workspace::Raised;

#[derive(Clone, Copy, Debug)]
pub(super) struct FileSupport {
    pub(super) images: bool,
    pub(super) embedded: bool,
}

#[derive(Debug)]
pub(super) enum AcpCommand {
    Prompt(Vec<ContentBlock>),
    Cancel,
    SetOption { option: String, value: String },
}

pub(crate) enum EditOutcome {
    Opened,
    FailedBeforeRewind(String),
    FailedAfterRewind(String),
}

pub(crate) struct Edit {
    pub(crate) source: Conversation,
    pub(crate) cursor: Option<Cursor>,
    pub(crate) history: String,
    pub(crate) seq: u64,
    pub(crate) text: String,
    pub(crate) attachments: Vec<Attachment>,
    pub(crate) opened: async_channel::Sender<EditOutcome>,
    pub(crate) stops: u64,
    pub(crate) rewound: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

pub(crate) struct Acp {
    pub(super) commands: async_channel::Sender<AcpCommand>,
    pub(in crate::thread) raised: Vec<Raised>,
    // The capabilities the agent advertised, once its session opened: before that nothing is
    // known, and a prompt with files waits rather than claiming the agent cannot take them.
    pub(super) files: Option<FileSupport>,
    // The session's request carried the note; before it opens, the `kg mcp` server keeps it.
    pub(crate) note: bool,
    pub(super) edit: Option<Edit>,
    pub(super) placed: std::collections::HashMap<String, u64>,
    pub(super) prompted: Option<u64>,
    pub(super) unplaced: Option<map::Cursor>,
    pub(super) _connection: RuntimeTask<()>,
}

impl Acp {
    pub(super) fn send(&self, command: AcpCommand) -> bool {
        self.commands.try_send(command).is_ok()
    }

    #[cfg(test)]
    pub(crate) fn close(&self) {
        self.commands.close();
    }
}

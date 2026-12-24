use kg_domain::PendingInteractionId;

use super::{Waiting, Workspace};

pub(crate) struct Question {
    pub(crate) title: String,
    pub(crate) detail: Option<kg_domain::ApprovalDetail>,
    pub(crate) options: Vec<kg_domain::InteractionOption>,
    pub(crate) fields: Option<Vec<kg_domain::AskField>>,
    pub(crate) other: bool,
}

pub(crate) fn take_reply(workspace: &mut Workspace, id: &PendingInteractionId) -> Option<Waiting> {
    workspace.pending.remove(id)
}

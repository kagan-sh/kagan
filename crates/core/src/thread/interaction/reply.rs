use kg_domain::PendingInteractionId;

use crate::workspace::core::Workspace;
use crate::workspace::waiting::Waiting;

pub(crate) fn take_reply(workspace: &mut Workspace, id: &PendingInteractionId) -> Option<Waiting> {
    workspace.pending.remove(id)
}

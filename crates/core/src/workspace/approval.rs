use super::waiting::{Approval, WaitingKind};

impl super::Workspace {
    pub fn approvals(&self) -> impl Iterator<Item = &Approval> {
        self.pending
            .values()
            .filter_map(|waiting| match &waiting.kind {
                WaitingKind::Standalone(approval) => Some(approval),
                WaitingKind::Thread(_) => None,
            })
    }

    #[must_use]
    pub fn standalone_approvals(&self) -> Vec<Approval> {
        self.approvals().cloned().collect()
    }
}

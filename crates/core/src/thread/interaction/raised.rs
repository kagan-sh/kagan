use kg_domain::{PendingInteractionId, ThreadId, Timestamp};

#[derive(Clone)]
pub(crate) struct Raised {
    pub(crate) id: PendingInteractionId,
    pub(super) thread_id: ThreadId,
    pub(super) asked_at: Timestamp,
    pub(super) attention_before: Timestamp,
}

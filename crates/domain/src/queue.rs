use serde::{Deserialize, Serialize};

use crate::{Attachment, MessageOrigin};

/// One message a chat thread holds until its reply ends.
///
/// `id` names the row inside its thread and is not reused while that row or a later one is kept,
/// so a window can edit, delete or steer the row the person pointed at even when a turn ended and
/// the front row went.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedMessage {
    pub id: u64,
    pub text: String,
    /// The files the message carries, kept with it across an edit and a restart.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    #[serde(skip)]
    pub origin: Option<MessageOrigin>,
}

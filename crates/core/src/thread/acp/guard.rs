//! The two things a chat puts in its session where a terminal line carries them in its flags
//! (decision 303).

use agent_client_protocol::v1::schema::{ContentBlock, Meta, SystemPrompt, TextContent};
use serde_json::json;

/// The note appended to the agent's own instructions, while it advertises the protocol's system
/// prompt.
pub(super) fn prompt(note: Option<&str>, advertised: bool) -> Option<SystemPrompt> {
    let note = note.filter(|_| advertised)?;
    Some(SystemPrompt::new(vec![ContentBlock::Text(
        TextContent::new(note),
    )]))
}

/// The pinned claude adapter's per-session options: the two tools `--disallowed-tools Task,Agent`
/// takes away from a terminal claude thread.
pub(super) fn meta(note: Option<&str>) -> Option<Meta> {
    note.map(|_| {
        Meta::from_iter([(
            "claudeCode".to_owned(),
            json!({ "options": { "disallowedTools": ["Task", "Agent"] } }),
        )])
    })
}

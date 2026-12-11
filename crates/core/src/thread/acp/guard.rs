//! The two things a chat puts in its session where a terminal line carries them in its flags
//! (decision 303).

use std::path::Path;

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

/// The pinned claude adapter's per-session options, when the thread carries a note: the two tools
/// `--disallowed-tools Task,Agent` takes away from a terminal claude thread, and the plugin folder
/// its `--plugin-dir` names.
pub(super) fn meta(note: bool, plugin: Option<&Path>) -> Option<Meta> {
    note.then(|| {
        let mut options = json!({ "disallowedTools": ["Task", "Agent"] });
        if let Some(plugin) = plugin {
            options["plugins"] = json!([{ "type": "local", "path": plugin.to_string_lossy() }]);
        }
        Meta::from_iter([("claudeCode".to_owned(), json!({ "options": options }))])
    })
}

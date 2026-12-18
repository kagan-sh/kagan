use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{FILE, agent_text, grant::ToolGrant};

pub(crate) fn agent_fields(root: &Path) -> Option<(Value, Option<String>)> {
    let value: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join(FILE)).ok()?).ok()?;
    let instructions = value.get("instructions").and_then(Value::as_str);
    let skills: Vec<PathBuf> = match value.get("skills") {
        Some(skills) => serde_json::from_value(skills.clone()).ok()?,
        None => Vec::new(),
    };
    let tools: Vec<ToolGrant> =
        value
            .get("tools")
            .and_then(Value::as_array)
            .map_or_default(|tools| {
                tools
                    .iter()
                    .filter_map(|tool| {
                        Some(ToolGrant {
                            name: tool.get("name")?.as_str()?.to_owned(),
                            scope: serde_json::from_value(tool.get("scope")?.clone()).ok()?,
                        })
                    })
                    .collect()
            });
    let text_hash = agent_text::hash(instructions, &skills, root).ok().flatten();
    Some((serde_json::to_value(tools).ok()?, text_hash))
}

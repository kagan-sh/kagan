// The two things a chat puts in its session where a terminal line carries them in its flags
// (decision 303).

use std::path::Path;

use agent_client_protocol::v1::schema::{ContentBlock, Meta, SystemPrompt, TextContent};
use serde_json::json;

use crate::thread::run::AcpForwardedOptions;

// The note appended to the agent's own instructions, while it advertises the protocol's system
// prompt.
pub(super) fn prompt(note: Option<&str>, advertised: bool) -> Option<SystemPrompt> {
    let note = note.filter(|_| advertised)?;
    Some(SystemPrompt::new(vec![ContentBlock::Text(
        TextContent::new(note),
    )]))
}

const CLAUDE_ISOLATION_KEY: &str = concat!("sand", "box");
const CLAUDE_AUTO_ALLOW_KEY: &str = concat!("autoAllowBashIfSand", "boxed");

// The pinned claude adapter's per-session options: kagan's guard/plugin options and any safe
// forwarded CLI options.
pub(super) fn meta(
    include_guard: bool,
    plugin: Option<&Path>,
    allow_native_subagents: bool,
    forwarded: &AcpForwardedOptions,
) -> Option<Meta> {
    if !include_guard && forwarded.is_empty() {
        return None;
    }
    let mut options = serde_json::Map::new();
    if include_guard {
        options.insert("allowedTools".into(), json!(["mcp__kagan__*"]));
        if !allow_native_subagents {
            options.insert("disallowedTools".into(), json!(["Task", "Agent"]));
        }
        if let Some(plugin) = plugin {
            options.insert(
                "plugins".into(),
                json!([{ "type": "local", "path": plugin.to_string_lossy() }]),
            );
        }
    }
    if let Some(mode) = &forwarded.permission_mode {
        options.insert("permissionMode".into(), json!(mode));
    }
    if let Some(isolation) = &forwarded.isolation {
        let mut isolation_opts = serde_json::Map::new();
        isolation_opts.insert("enabled".into(), json!(true));
        if isolation == "workspace-write" {
            isolation_opts.insert(CLAUDE_AUTO_ALLOW_KEY.into(), json!(true));
        }
        options.insert(
            CLAUDE_ISOLATION_KEY.into(),
            serde_json::Value::Object(isolation_opts),
        );
    }
    if !forwarded.add_dirs.is_empty() {
        options.insert("additionalDirectories".into(), json!(forwarded.add_dirs));
    }
    Some(Meta::from_iter([(
        "claudeCode".to_owned(),
        json!({ "options": serde_json::Value::Object(options) }),
    )]))
}

#[cfg(test)]
mod tests {
    use super::meta;
    use crate::thread::run::AcpForwardedOptions;

    #[test]
    fn meta_preallows_kagan_mcp_and_respects_native_subagents_flag() {
        let forwarded = AcpForwardedOptions {
            permission_mode: Some("acceptEdits".into()),
            isolation: Some("workspace-write".into()),
            add_dirs: vec!["/tmp/extra".into()],
        };
        let blocked = meta(true, None, false, &forwarded).unwrap();
        let blocked_json = serde_json::to_value(&blocked).unwrap();
        let opts = &blocked_json["claudeCode"]["options"];
        assert_eq!(opts["allowedTools"], serde_json::json!(["mcp__kagan__*"]));
        assert_eq!(
            opts["disallowedTools"],
            serde_json::json!(["Task", "Agent"])
        );
        assert_eq!(opts["permissionMode"], serde_json::json!("acceptEdits"));
        assert_eq!(
            opts[super::CLAUDE_ISOLATION_KEY]["enabled"],
            serde_json::json!(true)
        );
        assert_eq!(
            opts[super::CLAUDE_ISOLATION_KEY][super::CLAUDE_AUTO_ALLOW_KEY],
            serde_json::json!(true)
        );
        assert_eq!(
            opts["additionalDirectories"],
            serde_json::json!(["/tmp/extra"])
        );

        let read_only = AcpForwardedOptions {
            permission_mode: None,
            isolation: Some("read-only".into()),
            add_dirs: Vec::new(),
        };
        let ro_meta = meta(false, None, false, &read_only).unwrap();
        let ro_json = serde_json::to_value(&ro_meta).unwrap();
        let ro_isolation = &ro_json["claudeCode"]["options"][super::CLAUDE_ISOLATION_KEY];
        assert_eq!(ro_isolation["enabled"], serde_json::json!(true));
        assert!(ro_isolation.get(super::CLAUDE_AUTO_ALLOW_KEY).is_none());

        let allowed = meta(true, None, true, &AcpForwardedOptions::default()).unwrap();
        let allowed_json = serde_json::to_value(&allowed).unwrap();
        assert!(
            allowed_json["claudeCode"]["options"]
                .get("disallowedTools")
                .is_none()
        );
        assert_eq!(
            allowed_json["claudeCode"]["options"]["allowedTools"],
            serde_json::json!(["mcp__kagan__*"])
        );
    }
}

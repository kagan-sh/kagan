//! The saved preference keys that more than one crate reads or writes.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PreferenceScope {
    Shared,
    DeviceLocal,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreferenceChanged {
    pub key: String,
    pub value: serde_json::Value,
}

impl PreferenceChanged {
    #[must_use]
    pub fn scope(&self) -> PreferenceScope {
        scope(&self.key)
    }
}

#[must_use]
pub fn scope(key: &str) -> PreferenceScope {
    if key.contains('.') {
        return PreferenceScope::DeviceLocal;
    }
    match key {
        TERMINAL_FONT_SIZE
        | DENSITY
        | FONT_UI
        | FONT_TERMINAL
        | REVIEW_SPLIT
        | REVIEW_WRAP
        | SIDEBAR_COMPACT_ROWS
        | DRAWER_DEFAULT_OPEN
        | ACTIVITY_STRIP_VISIBLE
        | LEFT_SIDEBAR
        | LEFT_WIDTH
        | RIGHT_WIDTH => PreferenceScope::DeviceLocal,
        _ => PreferenceScope::Shared,
    }
}

pub const CONFIRM_ARCHIVE: &str = "confirm-archive";
pub const AGENT_INTEGRATION: &str = "agent-integration";
pub const ALLOW_NATIVE_SUBAGENTS: &str = "allow-native-subagents";
pub const DEFAULT_ACP_MODE: &str = "default-acp-mode";
pub const DEFAULT_ACP_MODE_MAX: usize = 80;
pub const NOTIFY: &str = "notify";
pub const PLUGIN_STATUS: &str = "plugin-status";
pub const PLUGIN_SAFE_MODE: &str = "plugin-safe-mode";
pub const UPDATE_CHECK: &str = "update-check";
pub const USAGE_LIMITS: &str = "usage-limits";
/// On until a person saves a value.
pub const USAGE_LIMITS_DEFAULT: bool = true;
pub const BRANCH_PREFIX: &str = "branch-prefix";
pub const TERMINAL_COPY_ON_SELECT: &str = "terminal-copy-on-select";
pub const TERMINAL_LINKS_BROWSER: &str = "terminal-links-browser";
pub const CHAT_LINKS_BROWSER: &str = "chat-links-browser";
pub const CHAT_LINKS_BROWSER_DEFAULT: bool = true;
pub const FONT_UI: &str = "font-ui";
pub const FONT_TERMINAL: &str = "font-terminal";
pub const FONT_NAME_MAX: usize = 80;
pub const DENSITY: &str = "density";
pub const DENSITIES: [&str; 3] = ["compact", "default", "roomy"];
pub const BRANCH_PREFIX_MAX: usize = 40;
pub const TERMINAL_FONT_SIZE: &str = "terminal-font-size";
pub const REVIEW_VIEWED: &str = "review-viewed";
pub const SETUP_GUIDE: &str = "setup-guide";
pub const SIDEBAR_ORDER: &str = "sidebar-order";
pub const SIDEBAR_ORDER_CURRENT: &str = "current";
pub const SIDEBAR_ORDER_ATTENTION: &str = "attention";
pub const SIDEBAR_ORDERS: [&str; 2] = [SIDEBAR_ORDER_CURRENT, SIDEBAR_ORDER_ATTENTION];
pub const SIDEBAR_HIDE_EMPTY_PROJECTS: &str = "sidebar-hide-empty-projects";
pub const SIDEBAR_UNREAD_FIRST: &str = "sidebar-unread-first";
/// Whether the maintenance pass deletes archived threads older than `DELETE_ARCHIVED_DAYS`.
pub const DELETE_ARCHIVED: &str = "delete-archived";
pub const DELETE_ARCHIVED_DAYS: &str = "delete-archived-days";
pub const DELETE_ARCHIVED_DAYS_DEFAULT: u32 = 30;
pub const DELETE_ARCHIVED_DAYS_MIN: u32 = 1;
/// Ten years, which is past any age a person would set; it only bounds a typed number.
pub const DELETE_ARCHIVED_DAYS_MAX: u32 = 3650;

/// The number of days a saved or typed value names, or `None` when it is outside the range.
#[must_use]
pub fn delete_archived_days(days: u64) -> Option<u32> {
    let days = u32::try_from(days).ok()?;
    (DELETE_ARCHIVED_DAYS_MIN..=DELETE_ARCHIVED_DAYS_MAX)
        .contains(&days)
        .then_some(days)
}
pub const RAIL_HIDDEN: &str = "rail-hidden";
/// Set in a preview app's own folder when a person approved its plugin there; it is never a window setting.
pub const PREVIEW: &str = "preview";

pub const TERMINAL_FONT_MIN: u8 = 9;
pub const TERMINAL_FONT_MAX: u8 = 24;
pub const TERMINAL_FONT_DEFAULT: u8 = 12;

pub const LEFT_SIDEBAR: &str = "left-sidebar";
pub const LEFT_WIDTH: &str = "left-width";
pub const RIGHT_WIDTH: &str = "right-width";
pub const SIDEBAR_COMPACT_ROWS: &str = "sidebar-compact-rows";
pub const DRAWER_DEFAULT_OPEN: &str = "drawer-default-open";
pub const ACTIVITY_STRIP_VISIBLE: &str = "activity-strip-visible";
pub const REVIEW_WRAP: &str = "review-wrap";
pub const REVIEW_SPLIT: &str = "review-split";
/// The widths, in pixels, a window's sidebars may be saved at.
pub const LEFT_WIDTH_RANGE: (f32, f32) = (200., 420.);
pub const RIGHT_WIDTH_RANGE: (f32, f32) = (240., 3840.);

/// The rule a branch prefix follows. Settings and the `kg` error both say it.
pub const BRANCH_PREFIX_RULE: &str = "It must end in / or -, such as feat/ or fix-.";

/// Whether `text` can start the branch names kagan makes: empty, or a git branch fragment such as `feat/`.
#[must_use]
pub fn valid_branch_prefix(text: &str) -> bool {
    text.is_empty()
        || (text.len() <= BRANCH_PREFIX_MAX
            && (text.ends_with('/') || text.ends_with('-'))
            && !text.starts_with("refs/")
            && crate::valid_branch(&format!("{text}x")))
}

/// Whether `text` can name a font family: empty for the theme's own font, or a family name of up to 80 bytes.
#[must_use]
pub fn valid_font_name(text: &str) -> bool {
    text.is_empty() || (text.len() <= FONT_NAME_MAX && !text.chars().any(crate::unsafe_char))
}

#[cfg(test)]
mod tests {
    use super::{PreferenceScope, scope};

    #[test]
    fn scope_splits_shared_from_device_local_preferences() {
        for key in [
            "review-viewed",
            "notify",
            "branch-prefix",
            "sidebar-order",
            "delete-archived",
        ] {
            assert_eq!(scope(key), PreferenceScope::Shared, "{key}");
        }
        for key in [
            "terminal-font-size",
            "density",
            "font-ui",
            "font-terminal",
            "review-split",
            "review-wrap",
            "sidebar-compact-rows",
            "drawer-default-open",
            "activity-strip-visible",
            "main.left-sidebar",
            "win2.right-width",
            "main.review-wrap",
        ] {
            assert_eq!(scope(key), PreferenceScope::DeviceLocal, "{key}");
        }
    }
}

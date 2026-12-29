use kg_domain::{OpError, OpResult, PreferenceOp, ThemeOp, ThemeSettings, prefs};
use serde::Deserialize as _;

use crate::host::database::{Database, Result};
use crate::workspace::WorkspaceHandle;

pub(crate) async fn theme(
    handle: &WorkspaceHandle,
    database: Database,
    op: ThemeOp,
) -> Result<OpResult> {
    match op {
        ThemeOp::Get => {
            let value = database.call(|store| store.setting("theme")).await?;
            let settings = value
                .map(serde_json::from_value)
                .transpose()?
                .unwrap_or_default();
            Ok(OpResult::Theme(settings))
        }
        ThemeOp::Set { theme, mode } => {
            if !kg_domain::valid_theme_choice(&theme) {
                return Err(OpError::Invalid(
                    "theme must be an id of lowercase letters, digits and dashes, or <plugin id>/<id>"
                        .into(),
                ));
            }
            let settings = ThemeSettings { theme, mode };
            let value = serde_json::to_value(&settings)?;
            database
                .call(move |store| store.set_setting("theme", &value))
                .await?;
            handle.changed()?;
            Ok(OpResult::Theme(settings))
        }
        ThemeOp::New { id, from } => {
            crate::workspace::drive(handle, crate::UiJob::NewTheme { id, from }).await
        }
        ThemeOp::Folder => {
            let dir = handle.update(|workspace, _| workspace.data_dir().join("themes"))?;
            let runtime = handle.runtime()?;
            runtime
                .spawn_blocking(move || {
                    std::fs::create_dir_all(&dir)?;
                    Ok(OpResult::Files(vec![dir]))
                })
                .await
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Flag,
    Notify,
    FontSize,
    LeftWidth,
    RightWidth,
    Map,
    BranchPrefix,
    Density,
    FontName,
    SidebarOrder,
    PluginIds,
    Days,
    SafeAcpMode,
}

const PREFERENCES: &[(&str, Kind)] = &[
    (prefs::CONFIRM_ARCHIVE, Kind::Flag),
    (prefs::AGENT_INTEGRATION, Kind::Flag),
    (prefs::ALLOW_NATIVE_SUBAGENTS, Kind::Flag),
    (prefs::DEFAULT_ACP_MODE, Kind::SafeAcpMode),
    (prefs::NOTIFY, Kind::Notify),
    (prefs::PLUGIN_STATUS, Kind::Flag),
    (prefs::PLUGIN_SAFE_MODE, Kind::Flag),
    (prefs::UPDATE_CHECK, Kind::Flag),
    (prefs::SETUP_GUIDE, Kind::Flag),
    (prefs::SIDEBAR_ORDER, Kind::SidebarOrder),
    (prefs::SIDEBAR_HIDE_EMPTY_PROJECTS, Kind::Flag),
    (prefs::SIDEBAR_UNREAD_FIRST, Kind::Flag),
    (prefs::SIDEBAR_COMPACT_ROWS, Kind::Flag),
    (prefs::DRAWER_DEFAULT_OPEN, Kind::Flag),
    (prefs::ACTIVITY_STRIP_VISIBLE, Kind::Flag),
    (prefs::DELETE_ARCHIVED, Kind::Flag),
    (prefs::DELETE_ARCHIVED_DAYS, Kind::Days),
    (prefs::TERMINAL_FONT_SIZE, Kind::FontSize),
    (prefs::BRANCH_PREFIX, Kind::BranchPrefix),
    (prefs::TERMINAL_COPY_ON_SELECT, Kind::Flag),
    (prefs::TERMINAL_LINKS_BROWSER, Kind::Flag),
    (prefs::CHAT_LINKS_BROWSER, Kind::Flag),
    (prefs::DENSITY, Kind::Density),
    (prefs::FONT_UI, Kind::FontName),
    (prefs::FONT_TERMINAL, Kind::FontName),
    (prefs::REVIEW_VIEWED, Kind::Map),
    (prefs::RAIL_HIDDEN, Kind::PluginIds),
];
const LAYOUT: &[(&str, Kind)] = &[
    (prefs::LEFT_SIDEBAR, Kind::Flag),
    (prefs::LEFT_WIDTH, Kind::LeftWidth),
    (prefs::RIGHT_WIDTH, Kind::RightWidth),
    (prefs::REVIEW_WRAP, Kind::Flag),
    (prefs::REVIEW_SPLIT, Kind::Flag),
];

fn kind(key: &str) -> Option<Kind> {
    if let Some((_, kind)) = PREFERENCES.iter().find(|(name, _)| *name == key) {
        return Some(*kind);
    }
    let name = window_layout(key)?;
    LAYOUT
        .iter()
        .find(|(candidate, _)| *candidate == name)
        .map(|(_, kind)| *kind)
}

// A sidebar width is refused, not clamped, outside its range, so the value read back is the one saved.
fn width(key: &str, value: &serde_json::Value, (min, max): (f32, f32)) -> Result<()> {
    f32::deserialize(value)
        .ok()
        .filter(|pixels| (min..=max).contains(pixels))
        .map(|_| ())
        .ok_or_else(|| {
            OpError::Invalid(format!(
                "{key} must be a number of pixels from {min} to {max}"
            ))
        })
}

fn accepts(kind: Kind, key: &str, value: &serde_json::Value) -> Result<()> {
    match kind {
        Kind::Flag => bool::deserialize(value)
            .map(|_| ())
            .map_err(|_| OpError::Invalid(format!("{key} must be true or false"))),
        Kind::FontSize => value
            .as_u64()
            .and_then(|size| u8::try_from(size).ok())
            .filter(|size| (prefs::TERMINAL_FONT_MIN..=prefs::TERMINAL_FONT_MAX).contains(size))
            .map(|_| ())
            .ok_or_else(|| {
                OpError::Invalid(format!(
                    "{key} must be an integer from {} to {}",
                    prefs::TERMINAL_FONT_MIN,
                    prefs::TERMINAL_FONT_MAX
                ))
            }),
        Kind::Notify => kg_domain::NotifyLevel::deserialize(value)
            .map(|_| ())
            .map_err(|_| OpError::Invalid(format!("{key} must be all, asks or off"))),
        Kind::LeftWidth => width(key, value, prefs::LEFT_WIDTH_RANGE),
        Kind::RightWidth => width(key, value, prefs::RIGHT_WIDTH_RANGE),
        Kind::FontName => value
            .as_str()
            .filter(|text| prefs::valid_font_name(text))
            .map(|_| ())
            .ok_or_else(|| {
                OpError::Invalid(format!(
                    "{key} must be a font family name of up to {} bytes, or empty",
                    prefs::FONT_NAME_MAX
                ))
            }),
        Kind::Density => value
            .as_str()
            .filter(|text| prefs::DENSITIES.contains(text))
            .map(|_| ())
            .ok_or_else(|| OpError::Invalid(format!("{key} must be compact, default or roomy"))),
        Kind::SidebarOrder => value
            .as_str()
            .filter(|text| prefs::SIDEBAR_ORDERS.contains(text))
            .map(|_| ())
            .ok_or_else(|| OpError::Invalid(format!("{key} must be current or attention"))),
        Kind::BranchPrefix => value
            .as_str()
            .filter(|text| prefs::valid_branch_prefix(text))
            .map(|_| ())
            .ok_or_else(|| {
                OpError::Invalid(format!(
                    "{key} must be empty, or up to {} bytes. {}",
                    prefs::BRANCH_PREFIX_MAX,
                    prefs::BRANCH_PREFIX_RULE
                ))
            }),
        Kind::Map => std::collections::BTreeMap::<String, String>::deserialize(value)
            .map(|_| ())
            .map_err(|_| OpError::Invalid(format!("{key} must be a map"))),
        Kind::Days => value
            .as_u64()
            .and_then(prefs::delete_archived_days)
            .map(|_| ())
            .ok_or_else(|| {
                OpError::Invalid(format!(
                    "{key} must be a whole number of days from {} to {}",
                    prefs::DELETE_ARCHIVED_DAYS_MIN,
                    prefs::DELETE_ARCHIVED_DAYS_MAX
                ))
            }),
        Kind::PluginIds => Vec::<kg_domain::PluginId>::deserialize(value)
            .ok()
            .filter(|ids| ids.iter().all(kg_domain::PluginId::valid))
            .map(|_| ())
            .ok_or_else(|| {
                OpError::Invalid(format!(
                    "{key} must be a list of plugin ids, such as [\"hello\"]"
                ))
            }),
        Kind::SafeAcpMode => safe_acp_mode(key, value),
    }
}

fn safe_acp_mode(key: &str, value: &serde_json::Value) -> Result<()> {
    let text = value
        .as_str()
        .filter(|text| {
            text.len() <= prefs::DEFAULT_ACP_MODE_MAX && !text.chars().any(kg_domain::unsafe_char)
        })
        .ok_or_else(|| {
            OpError::Invalid(format!(
                "{key} must be a mode name of up to {} bytes, or empty",
                prefs::DEFAULT_ACP_MODE_MAX
            ))
        })?;
    if !text.is_empty() && kg_domain::ModeRisk::of(text, text) {
        return Err(OpError::Invalid(format!("{key} cannot be a risky mode")));
    }
    Ok(())
}

pub(crate) async fn preference(
    handle: &WorkspaceHandle,
    database: Database,
    op: PreferenceOp,
    from_socket: bool,
) -> Result<OpResult> {
    match op {
        PreferenceOp::Get { key } => {
            known_preference(&key)?;
            if from_socket
                && kg_domain::prefs::scope(&key) == kg_domain::PreferenceScope::DeviceLocal
            {
                return Err(OpError::Invalid(format!(
                    "preference {key} is device-local"
                )));
            }
            let key = key.clone();
            let value = database
                .call(move |store| store.setting(&key))
                .await?
                .unwrap_or(serde_json::Value::Null);
            Ok(OpResult::Setting(value))
        }
        PreferenceOp::Set { key, value } => {
            preference_value(&key, &value)?;
            if from_socket
                && kg_domain::prefs::scope(&key) == kg_domain::PreferenceScope::DeviceLocal
            {
                return Err(OpError::Invalid(format!(
                    "preference {key} is device-local"
                )));
            }
            let changed = kg_domain::prefs::PreferenceChanged {
                key: key.clone(),
                value: value.clone(),
            };
            let safe_mode =
                (key == prefs::PLUGIN_SAFE_MODE).then(|| value.as_bool().unwrap_or(false));
            let key = key.clone();
            let saved = value.clone();
            database
                .call(move |store| store.set_setting(&key, &saved))
                .await?;
            if let Some(on) = safe_mode {
                handle.forward(crate::PluginRequest::SafeMode(on)).await?;
            }
            handle.publish_preference(changed);
            handle.changed()?;
            Ok(OpResult::Setting(value))
        }
    }
}

fn preference_value(key: &str, value: &serde_json::Value) -> Result<()> {
    let kind = kind(key).ok_or_else(|| OpError::Invalid(format!("unknown preference {key}")))?;
    accepts(kind, key, value)
}

/// Validates a preference key and, when given, its value.
///
/// # Errors
///
/// Returns `OpError::Invalid` when the key is unknown or the value has the wrong shape.
pub fn validate_preference(key: &str, value: Option<&serde_json::Value>) -> Result<()> {
    match value {
        Some(value) => preference_value(key, value),
        None => known_preference(key),
    }
}

// The sidebar layout of one window. The layout is saved per window, as `<window>.<name>`, so
// two windows keep their own sidebars. Returns the name, such as `left-width`.
fn window_layout(key: &str) -> Option<&str> {
    let (window, name) = key.split_once('.')?;
    let window_ok = !window.is_empty()
        && window
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    (window_ok && LAYOUT.iter().any(|(candidate, _)| *candidate == name)).then_some(name)
}

fn known_preference(key: &str) -> Result<()> {
    kind(key)
        .map(|_| ())
        .ok_or_else(|| OpError::Invalid(format!("unknown preference {key}")))
}

#[cfg(test)]
#[path = "limits_test.rs"]
mod limits_tests;
#[cfg(test)]
#[path = "review_wrap_test.rs"]
mod review_wrap_tests;

#[cfg(any(test, feature = "test"))]
#[must_use]
pub fn preference_help_keys() -> (Vec<&'static str>, Vec<&'static str>) {
    (
        PREFERENCES.iter().map(|(name, _)| *name).collect(),
        LAYOUT.iter().map(|(name, _)| *name).collect(),
    )
}

mod ops;

use std::io::Read as _;
use std::path::{Path, PathBuf};

use kg_core::{PROGRAM_KEY, for_window, function_key, parse_chord};
use kg_core::{Runtime, WorkspaceHandle};
use kg_domain::{Keymap, OpError};

const KEYMAP_FILE: &str = "keymap.json";
const KEYMAP_MAX: u64 = 64 * 1024;

pub fn install(workspace: &WorkspaceHandle) {
    if let Err(error) = workspace.set_keymap_handler(ops::run) {
        kg_core::log::error(format_args!("could not install keymap operations: {error}"));
    }
    if let Err(error) = reload(workspace) {
        kg_core::log::error(format_args!("could not read the keymap file: {error}"));
    }
}

pub(crate) fn reload(workspace: &WorkspaceHandle) -> Result<(), OpError> {
    let path = workspace.read(|workspace, _| keymap_file(workspace.data_dir()))?;
    let (keymap, error) = match read_keymap_file(&path) {
        Ok(Some(keymap)) => (keymap, None),
        Ok(None) => (Keymap::default(), None),
        Err(error) => (
            workspace.read(|workspace, _| workspace.keymap().clone())?,
            Some(error.to_string()),
        ),
    };
    let same = workspace.read(|workspace, _| {
        *workspace.keymap() == keymap && workspace.keymap_error() == error.as_deref()
    })?;
    if same {
        return Ok(());
    }
    workspace.set_keymap(keymap, error)
}

pub(crate) fn keymap_file(data_dir: &Path) -> PathBuf {
    data_dir.join(KEYMAP_FILE)
}

fn keymap_path(workspace: &WorkspaceHandle) -> Result<PathBuf, OpError> {
    workspace.read(|workspace, _| keymap_file(workspace.data_dir()))
}

fn runtime(workspace: &WorkspaceHandle) -> Result<Runtime, OpError> {
    workspace.read(|workspace, _| workspace.runtime().clone())
}

pub(crate) async fn save_keymap(
    workspace: &WorkspaceHandle,
    overrides: &Keymap,
) -> Result<(), OpError> {
    let path = keymap_path(workspace)?;
    let runtime = runtime(workspace)?;
    let keymap = overrides.clone();
    runtime
        .spawn_blocking(move || write_keymap(&path, &keymap))
        .await?;
    workspace.set_keymap(overrides.clone(), None)
}

pub(crate) async fn load_keymap(workspace: &WorkspaceHandle) -> Result<Keymap, OpError> {
    let path = keymap_path(workspace)?;
    let runtime = runtime(workspace)?;
    let read = runtime
        .spawn_blocking(move || read_keymap_file(&path))
        .await?;
    Ok(read.unwrap_or_default())
}

#[expect(
    clippy::disallowed_types,
    reason = "desktop client-local keymap file read"
)]
pub(crate) fn read_keymap_file(path: &Path) -> Result<Option<Keymap>, OpError> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(KEYMAP_MAX + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > KEYMAP_MAX {
        return Err(OpError::Invalid(format!(
            "{} is larger than 64 KiB",
            path.display()
        )));
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| OpError::Invalid(format!("{} is not text", path.display())))?;
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|error| OpError::Invalid(format!("{} is not a keymap: {error}", path.display())))
}

#[expect(
    clippy::disallowed_methods,
    reason = "desktop client-local keymap file write"
)]
pub(crate) fn write_keymap(path: &Path, keymap: &Keymap) -> Result<(), OpError> {
    let mut text = serde_json::to_string_pretty(keymap)?;
    text.push('\n');
    let mut temp = path.as_os_str().to_os_string();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    let written = std::fs::write(&temp, text).and_then(|()| std::fs::rename(&temp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written.map_err(OpError::from)
}

pub(crate) fn sequence(key: &str, context: kg_domain::KeyContext) -> Result<String, OpError> {
    if key.trim().is_empty() {
        return Err(OpError::Invalid("key cannot be empty".into()));
    }
    key.split_whitespace()
        .enumerate()
        .map(|(at, key)| chord_at(key, at == 0, context))
        .collect::<Result<Vec<_>, _>>()
        .map(|keys| keys.join(" "))
}

pub(crate) fn chord_at(
    key: &str,
    first: bool,
    context: kg_domain::KeyContext,
) -> Result<String, OpError> {
    if key.trim().is_empty() {
        return Err(OpError::Invalid("key cannot be empty".into()));
    }
    let parsed = parse_chord(key, kg_domain::KeyPlatform::host())
        .map_err(|error| OpError::Invalid(error.to_string()))?;
    let name = parsed.key.as_str();
    let letter_or_mark = name.chars().count() == 1
        && name
            .chars()
            .all(|ch| ch.is_alphanumeric() || ch.is_ascii_punctuation());
    let valid = letter_or_mark
        || matches!(
            name,
            "enter"
                | "tab"
                | "space"
                | "backspace"
                | "delete"
                | "escape"
                | "left"
                | "right"
                | "up"
                | "down"
                | "home"
                | "end"
                | "pageup"
                | "pagedown"
                | "insert"
        )
        || function_key(name);
    if !valid || parsed.key_char.is_some() {
        return Err(OpError::Invalid(format!("unknown key {name}")));
    }
    if first && takes_program_key(context) && !for_window(&parsed) {
        return Err(OpError::Invalid(PROGRAM_KEY.into()));
    }
    Ok(parsed.unparse(kg_domain::KeyPlatform::host()))
}

fn takes_program_key(context: kg_domain::KeyContext) -> bool {
    !matches!(
        context,
        kg_domain::KeyContext::Chat
            | kg_domain::KeyContext::Review
            | kg_domain::KeyContext::ReviewTree
    )
}

pub(crate) fn keymap_conflict(
    action: &str,
    key: &str,
    overrides: &Keymap,
    platform: kg_domain::KeyPlatform,
) -> Option<String> {
    let entered = keys_for(key, platform)?;
    let context = context_for(action, overrides);
    let taken: Vec<_> = effective(overrides, platform)
        .into_iter()
        .filter(|(_, name, other)| name != action && context == *other)
        .map(|(keys, name, _)| (keys, name))
        .collect();
    fixed_conflict(&entered, platform).or_else(|| kg_core::conflict(&taken, &entered))
}

pub(crate) fn fixed_owner(chord: &str, platform: kg_domain::KeyPlatform) -> Option<String> {
    fixed_conflict(&keys_for(chord, platform)?, platform)
}

fn fixed_conflict(entered: &[String], platform: kg_domain::KeyPlatform) -> Option<String> {
    kg_core::FIXED_KEYS.iter().find_map(|key| {
        let fixed = keys_for(key.chord(platform), platform)?;
        kg_core::overlaps(&fixed, entered).then(|| key.name.to_owned())
    })
}

fn context_for(action: &str, overrides: &Keymap) -> kg_domain::KeyContext {
    overrides.context_of(action).unwrap_or_else(|| {
        kg_core::SHORTCUTS
            .iter()
            .find(|shortcut| shortcut.name == action)
            .map_or(kg_domain::KeyContext::Window, |shortcut| {
                shortcut.scope.context()
            })
    })
}

fn effective(
    overrides: &Keymap,
    platform: kg_domain::KeyPlatform,
) -> Vec<(Vec<String>, String, kg_domain::KeyContext)> {
    kg_core::SHORTCUTS
        .iter()
        .filter_map(|shortcut| {
            let default = kg_core::default_chord(shortcut.name, platform).unwrap_or_default();
            let context = context_for(shortcut.name, overrides);
            let chord = match overrides.binding(shortcut.name) {
                Some("") => return None,
                Some(saved) if keys_for(saved, platform).is_some() => saved,
                _ => &default,
            };
            keys_for(chord, platform).map(|keys| (keys, shortcut.name.to_owned(), context))
        })
        .collect()
}

pub(crate) fn fixed_collision(keymap: &Keymap, platform: kg_domain::KeyPlatform) -> Option<String> {
    keymap.bindings.values().flatten().find_map(|(_, key)| {
        let entered = keys_for(key, platform)?;
        fixed_conflict(&entered, platform)
    })
}

fn keys_for(chord: &str, platform: kg_domain::KeyPlatform) -> Option<Vec<String>> {
    if chord.trim().is_empty() {
        return None;
    }
    chord
        .split_whitespace()
        .map(|key| {
            parse_chord(key, platform)
                .ok()
                .map(|key| key.unparse(platform))
        })
        .collect()
}

pub(crate) fn collisions(keymap: &Keymap, platform: kg_domain::KeyPlatform) -> Vec<String> {
    let bindings = effective(keymap, platform);
    let mut found = Vec::new();
    for (at, (keys, name, context)) in bindings.iter().enumerate() {
        for (other_keys, other, other_context) in &bindings[at + 1..] {
            if name != other && *context == *other_context && kg_core::overlaps(keys, other_keys) {
                let short = if other_keys.starts_with(keys) {
                    keys
                } else {
                    other_keys
                };
                found.push(format!("{}: {name} and {other}", short.join(" ")));
            }
        }
        if let Some(fixed) = fixed_conflict(keys, platform) {
            found.push(format!("{}: {name} and {fixed}", keys.join(" ")));
        }
    }
    found
}

pub(crate) fn keymap_warnings(
    overrides: &Keymap,
    platform: kg_domain::KeyPlatform,
) -> Vec<(String, String)> {
    let bindings = effective(overrides, platform);
    let mut found = Vec::new();
    for (at, (keys, name, context)) in bindings.iter().enumerate() {
        for (other_keys, other, other_context) in &bindings[at + 1..] {
            if name != other
                && context != other_context
                && context.can_overlap(*other_context)
                && kg_core::overlaps(keys, other_keys)
            {
                found.push((name.clone(), other.clone()));
            }
        }
    }
    found
}

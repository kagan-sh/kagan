use std::io::Read as _;
use std::path::{Path, PathBuf};

use gpui::{AsyncApp, WeakEntity};
use kg_domain::{KeyContext, KeyPlatform, OpError, SHORTCUTS};

use crate::Workspace;
use crate::common::closed;
use crate::host::database::Result;
use crate::runtime::Runtime;
use crate::settings::function_key;
use crate::settings::keys::{PROGRAM_KEY, for_window, os, parse_chord};

const KEYMAP_FILE: &str = "keymap.json";

/// The keymap file in a data folder. One folder is one machine, so it names no platform.
#[must_use]
pub fn keymap_file(data_dir: &Path) -> PathBuf {
    data_dir.join(KEYMAP_FILE)
}

pub(super) async fn save_keymap(
    this: &WeakEntity<Workspace>,
    overrides: &kg_domain::Keymap,
    cx: &mut AsyncApp,
) -> Result<()> {
    let path = keymap_path(this, cx)?;
    let runtime = crate::workspace::runtime(this, cx)?;
    let keymap = overrides.clone();
    runtime
        .spawn_blocking(move || write_keymap(&path, &keymap))
        .await?;
    remember_keymap(this, cx).await
}

fn keymap_path(this: &WeakEntity<Workspace>, cx: &mut AsyncApp) -> Result<PathBuf> {
    let dir = this
        .update(cx, |workspace, _| workspace.data_dir.clone())
        .map_err(closed)?;
    Ok(keymap_file(&dir))
}

pub(crate) async fn remember_keymap(this: &WeakEntity<Workspace>, cx: &mut AsyncApp) -> Result<()> {
    let path = keymap_path(this, cx)?;
    let runtime = crate::workspace::runtime(this, cx)?;
    let (overrides, error) = match read_keymap(path, &runtime).await {
        Ok(Some(keymap)) => (keymap, None),
        Ok(None) => (kg_domain::Keymap::default(), None),
        // A file the person edited by hand is reported by the keymap ops and Settings; the window
        // keeps the last map it read and still starts.
        Err(error) => {
            let kept = this
                .update(cx, |workspace, _| workspace.keymap().clone())
                .map_err(closed)?;
            (kept, Some(error.to_string()))
        }
    };
    this.update(cx, |workspace, cx| {
        workspace.set_keymap(overrides, error);
        cx.emit(crate::WorkspaceEvent::Changed);
        cx.notify();
    })
    .map_err(closed)?;
    Ok(())
}

pub(super) async fn load_keymap(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
) -> Result<kg_domain::Keymap> {
    let path = keymap_path(this, cx)?;
    let runtime = crate::workspace::runtime(this, cx)?;
    Ok(read_keymap(path, &runtime).await?.unwrap_or_default())
}

async fn read_keymap(path: PathBuf, runtime: &Runtime) -> Result<Option<kg_domain::Keymap>> {
    runtime
        .spawn_blocking(move || read_keymap_file(&path))
        .await
}

// The most a keymap file may hold. A larger file is a mistake and would be read on a timer.
const KEYMAP_MAX: u64 = 64 * 1024;

pub(crate) fn read_keymap_file(path: &Path) -> Result<Option<kg_domain::Keymap>> {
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

pub(super) fn write_keymap(path: &Path, keymap: &kg_domain::Keymap) -> Result<()> {
    let mut text = serde_json::to_string_pretty(keymap)?;
    text.push('\n');
    Ok(crate::host::disk::write_atomic(path, &text)?)
}

pub(super) fn sequence(key: &str, context: KeyContext) -> Result<String> {
    if key.trim().is_empty() {
        return Err(OpError::Invalid("key cannot be empty".into()));
    }
    key.split_whitespace()
        .enumerate()
        .map(|(at, key)| chord_at(key, at == 0, context))
        .collect::<Result<Vec<_>>>()
        .map(|keys| keys.join(" "))
}

// Only a window shortcut's first key must stay clear of the program; a key scoped to a surface
// where the terminal is not listening may be plain, and a later key of a sequence is typed while
// its chord is pending.
pub(crate) fn chord_at(key: &str, first: bool, context: KeyContext) -> Result<String> {
    if key.trim().is_empty() {
        return Err(OpError::Invalid("key cannot be empty".into()));
    }
    let parsed = parse_chord(key, KeyPlatform::host())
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
    Ok(parsed.unparse(crate::host_os()))
}

fn takes_program_key(context: KeyContext) -> bool {
    !matches!(
        context,
        KeyContext::Chat | KeyContext::Review | KeyContext::ReviewTree
    )
}

pub(crate) fn keymap_conflict(
    action: &str,
    key: &str,
    overrides: &kg_domain::Keymap,
    platform: KeyPlatform,
) -> Option<String> {
    let entered = keys_for(key, platform)?;
    let context = context_for(action, overrides);
    let taken: Vec<_> = effective(overrides, platform)
        .into_iter()
        .filter(|(_, name, other)| name != action && context == *other)
        .map(|(keys, name, _)| (keys, name))
        .collect();
    // A fixed key is checked first: a saved binding that masks it must not hide the owner that
    // actually keeps the key.
    fixed_conflict(&entered, platform).or_else(|| kg_domain::conflict(&taken, &entered))
}

/// The fixed key that owns `chord`, if one does: a fixed key keeps its key in every context, so a
/// saved chord it starts with can never run.
#[must_use]
pub fn fixed_owner(chord: &str, platform: KeyPlatform) -> Option<String> {
    fixed_conflict(&keys_for(chord, platform)?, platform)
}

// A fixed key belongs to the OS or the window in every context, so a deeper surface can never
// take it.
fn fixed_conflict(entered: &[String], platform: KeyPlatform) -> Option<String> {
    kg_domain::FIXED_KEYS.iter().find_map(|key| {
        let fixed = keys_for(key.chord(platform), platform)?;
        kg_domain::overlaps(&fixed, entered).then(|| key.name.to_owned())
    })
}

fn context_for(action: &str, overrides: &kg_domain::Keymap) -> KeyContext {
    overrides.context_of(action).unwrap_or_else(|| {
        SHORTCUTS
            .iter()
            .find(|shortcut| shortcut.name == action)
            .map_or(KeyContext::Window, |shortcut| shortcut.scope.context())
    })
}

fn effective(
    overrides: &kg_domain::Keymap,
    platform: KeyPlatform,
) -> Vec<(Vec<String>, String, KeyContext)> {
    SHORTCUTS
        .iter()
        .filter_map(|shortcut| {
            let default = kg_domain::default_chord(shortcut.name, platform).unwrap_or_default();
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

pub(super) fn fixed_collision(keymap: &kg_domain::Keymap, platform: KeyPlatform) -> Option<String> {
    keymap.bindings.values().flatten().find_map(|(_, key)| {
        let entered = keys_for(key, platform)?;
        fixed_conflict(&entered, platform)
    })
}

fn keys_for(chord: &str, platform: KeyPlatform) -> Option<Vec<String>> {
    if chord.trim().is_empty() {
        return None;
    }
    chord
        .split_whitespace()
        .map(|key| {
            parse_chord(key, platform)
                .ok()
                .map(|key| key.unparse(os(platform)))
        })
        .collect()
}

pub(crate) fn collisions(overrides: &kg_domain::Keymap, platform: KeyPlatform) -> Vec<String> {
    let bindings = effective(overrides, platform);
    let mut found = Vec::new();
    for (at, (keys, name, context)) in bindings.iter().enumerate() {
        for (other_keys, other, other_context) in &bindings[at + 1..] {
            if name != other && *context == *other_context && kg_domain::overlaps(keys, other_keys)
            {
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

/// Pairs whose keys overlap across contexts that can hold the keyboard at once. The deeper
/// context wins, so the list is a warning rather than a collision.
#[must_use]
pub fn keymap_warnings(
    overrides: &kg_domain::Keymap,
    platform: KeyPlatform,
) -> Vec<(String, String)> {
    let bindings = effective(overrides, platform);
    let mut found = Vec::new();
    for (at, (keys, name, context)) in bindings.iter().enumerate() {
        for (other_keys, other, other_context) in &bindings[at + 1..] {
            if name != other
                && context != other_context
                && context.can_overlap(*other_context)
                && kg_domain::overlaps(keys, other_keys)
            {
                found.push((name.clone(), other.clone()));
            }
        }
    }
    found
}

impl Workspace {
    /// Rereads an edited keymap file. One it cannot read keeps the last map, and Settings shows why.
    pub fn reload_keymap(&mut self, cx: &mut gpui::Context<Self>) {
        let path = keymap_file(&self.data_dir);
        let (keymap, error) = match read_keymap_file(&path) {
            Ok(Some(keymap)) => (keymap, None),
            Ok(None) => (kg_domain::Keymap::default(), None),
            Err(error) => (self.keymap().clone(), Some(error.to_string())),
        };
        if keymap == *self.keymap() && error.as_deref() == self.keymap_error() {
            return;
        }
        self.set_keymap(keymap, error);
        cx.emit(crate::WorkspaceEvent::Changed);
        cx.notify();
    }
}

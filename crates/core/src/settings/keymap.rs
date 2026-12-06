use std::collections::BTreeSet;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use gpui_kit::{AppContext as _, AsyncApp, WeakEntity};
use kg_domain::{
    KEYMAP_VERSION, KeyContext, KeyPlatform, KeymapAction, KeymapOp, OpError, OpResult,
    PluginKeymap, SHORTCUTS, Shortcut, expand_secondary,
};

use crate::host::database::{Database, Result};
use crate::settings::function_key;
use crate::settings::keys::{PROGRAM_KEY, for_window, os, parse_chord};
use crate::workspace::closed;
use crate::{PluginRequest, Workspace};

const KEYMAP: &str = "keymap";
const KEYMAP_FILE: &str = "keymap.json";

/// The keymap file in a data folder. One data directory is one machine, so the file is not
/// scoped to a platform.
#[must_use]
pub fn keymap_file(data_dir: &Path) -> PathBuf {
    data_dir.join(KEYMAP_FILE)
}

pub(crate) async fn keymap(
    this: &WeakEntity<Workspace>,
    database: Database,
    op: KeymapOp,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    match op {
        KeymapOp::Get => {
            let mut value = serde_json::to_value(load_keymap(this, &database, cx).await?)?;
            let OpResult::Setting(plugins) =
                crate::dispatch::forward(this, PluginRequest::Keymap(PluginKeymap::Get), cx)
                    .await?
            else {
                return Err(OpError::Failed("plugin shortcuts could not be read".into()));
            };
            value["plugins"] = plugins;
            Ok(OpResult::Setting(value))
        }
        KeymapOp::Export { path } => {
            let keymap = load_keymap(this, &database, cx).await?;
            if let Some(path) = path {
                let written = path.clone();
                cx.background_spawn(async move { write_keymap(&written, &keymap) })
                    .await?;
                Ok(OpResult::Files(vec![path]))
            } else {
                Ok(OpResult::Setting(serde_json::to_value(keymap)?))
            }
        }
        KeymapOp::Import { file, force } => import(this, &database, file, force, cx).await,
        KeymapOp::Check { platform } => {
            let platform = platform.unwrap_or_else(KeyPlatform::host);
            let collisions = collisions(&load_keymap(this, &database, cx).await?, platform);
            let stdout = if collisions.is_empty() {
                "No collisions.\n".to_owned()
            } else {
                format!("{}\n", collisions.join("\n"))
            };
            Ok(OpResult::Cli {
                exit_code: i32::from(!collisions.is_empty()),
                stdout,
                stderr: String::new(),
            })
        }
        KeymapOp::Set {
            action,
            key,
            reset,
            replace,
        } => match KeymapAction::parse(&action)? {
            KeymapAction::Plugin { .. } => {
                let key = if reset {
                    key
                } else {
                    sequence(&key, KeyContext::Window)?
                };
                let op = PluginKeymap::Set { action, key, reset };
                crate::dispatch::forward(this, PluginRequest::Keymap(op), cx).await
            }
            KeymapAction::BuiltIn(shortcut) => {
                set_built_in(this, &database, shortcut, &key, reset, replace, cx).await
            }
        },
        KeymapOp::Remove { action } => match KeymapAction::parse(&action)? {
            KeymapAction::Plugin { .. } => {
                crate::dispatch::forward(
                    this,
                    PluginRequest::Keymap(PluginKeymap::Remove { action }),
                    cx,
                )
                .await
            }
            KeymapAction::BuiltIn(shortcut) => {
                let mut overrides = load_keymap(this, &database, cx).await?;
                overrides.unbind(shortcut.name.to_owned(), shortcut.scope.context());
                store_keymap(this, &overrides, cx).await
            }
        },
        KeymapOp::Reset { context } => {
            let mut overrides = load_keymap(this, &database, cx).await?;
            match context {
                Some(context) => overrides.reset_context(context),
                None => overrides.clear(),
            }
            store_keymap(this, &overrides, cx).await
        }
    }
}

async fn set_built_in(
    this: &WeakEntity<Workspace>,
    database: &Database,
    shortcut: &Shortcut,
    key: &str,
    reset: bool,
    replace: bool,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let context = shortcut.scope.context();
    let mut overrides = load_keymap(this, database, cx).await?;
    if reset {
        overrides.reset(shortcut.name);
    } else {
        let key = sequence(key, context)?;
        let mut conflict = keymap_conflict(shortcut.name, &key, &overrides, KeyPlatform::host());
        if conflict.is_none() && context.can_overlap(KeyContext::Window) {
            conflict = plugin_conflict(this, &key, cx).await?;
        }
        if let Some(owner) = conflict {
            if !replace {
                return Err(OpError::Conflict(owner));
            }
            if kg_domain::FIXED_KEYS.iter().any(|key| key.name == owner) {
                return Err(OpError::Invalid(format!(
                    "{owner} is a fixed system key; it keeps its key"
                )));
            }
            let KeymapAction::BuiltIn(taken) = KeymapAction::parse(&owner)? else {
                return Err(OpError::Invalid(format!(
                    "{owner} is a plugin command. Remove its key first."
                )));
            };
            overrides.unbind(taken.name.to_owned(), taken.scope.context());
        }
        overrides.set(shortcut.name.to_owned(), context, key);
    }
    store_keymap(this, &overrides, cx).await
}

async fn plugin_conflict(
    this: &WeakEntity<Workspace>,
    key: &str,
    cx: &mut AsyncApp,
) -> Result<Option<String>> {
    let keys = key.split_whitespace().map(str::to_owned).collect();
    let OpResult::Text(owner) = crate::dispatch::forward(
        this,
        PluginRequest::Keymap(PluginKeymap::Conflict { keys }),
        cx,
    )
    .await?
    else {
        return Err(OpError::Failed("plugin shortcuts could not be read".into()));
    };
    Ok((!owner.is_empty()).then_some(owner))
}

async fn import(
    this: &WeakEntity<Workspace>,
    database: &Database,
    file: Option<PathBuf>,
    force: bool,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let path = file.ok_or_else(|| OpError::Invalid("give a keymap file".into()))?;
    let text = read_import(&path, cx).await?;
    let imported: kg_domain::Keymap = serde_json::from_str(&text).map_err(|error| {
        OpError::Invalid(format!("{} is not a keymap: {error}", path.display()))
    })?;
    validate(&imported)?;
    let platform = KeyPlatform::host();
    if let Some(fixed) = fixed_collision(&imported, platform) {
        return Err(OpError::Conflict(fixed));
    }
    let found = collisions(&imported, platform);
    if !found.is_empty() && !force {
        return Err(OpError::Conflict(found[0].clone()));
    }
    let current = load_keymap(this, database, cx).await?;
    let diff = changes(&current, &imported, platform);
    save_keymap(this, &imported, cx).await?;
    Ok(OpResult::Warnings(diff))
}

async fn read_import(path: &Path, cx: &mut AsyncApp) -> Result<String> {
    let path = path.to_owned();
    cx.background_spawn(async move {
        if path == Path::new("-") {
            let mut text = String::new();
            std::io::stdin().read_to_string(&mut text)?;
            return Ok(text);
        }
        let mut text = String::new();
        std::fs::File::open(&path)?.read_to_string(&mut text)?;
        Ok(text)
    })
    .await
}

fn validate(keymap: &kg_domain::Keymap) -> Result<()> {
    for (context, bindings) in &keymap.bindings {
        if *context == KeyContext::Terminal {
            return Err(OpError::Invalid(
                "the terminal context cannot hold a value".into(),
            ));
        }
        for (action, key) in bindings {
            let KeymapAction::BuiltIn(shortcut) = KeymapAction::parse(action)? else {
                return Err(OpError::Invalid(format!(
                    "{action} is a plugin command; set it with kg keymap set"
                )));
            };
            let belongs = shortcut.scope.context();
            if *context != belongs {
                return Err(OpError::Invalid(format!(
                    "{action} belongs in {}",
                    belongs.title()
                )));
            }
            if !key.trim().is_empty() {
                sequence(key, *context)?;
            }
        }
    }
    Ok(())
}

/// What an import changes, one line per saved key.
fn changes(old: &kg_domain::Keymap, new: &kg_domain::Keymap, platform: KeyPlatform) -> Vec<String> {
    let mut names = BTreeSet::new();
    for keymap in [old, new] {
        for bindings in keymap.bindings.values() {
            names.extend(bindings.keys().cloned());
        }
    }
    names
        .into_iter()
        .filter_map(|name| {
            let before = old.binding(&name).unwrap_or_default();
            let after = new.binding(&name).unwrap_or_default();
            (before != after).then(|| {
                let shown = |chord: &str| {
                    if chord.is_empty() {
                        "not set".to_owned()
                    } else {
                        expand_secondary(chord, platform)
                    }
                };
                format!("{name}: {} -> {}", shown(before), shown(after))
            })
        })
        .collect()
}

async fn store_keymap(
    this: &WeakEntity<Workspace>,
    overrides: &kg_domain::Keymap,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    save_keymap(this, overrides, cx).await?;
    Ok(OpResult::Setting(
        serde_json::json!({ "ok": true, "version": KEYMAP_VERSION }),
    ))
}

async fn save_keymap(
    this: &WeakEntity<Workspace>,
    overrides: &kg_domain::Keymap,
    cx: &mut AsyncApp,
) -> Result<()> {
    let path = keymap_path(this, cx)?;
    let keymap = overrides.clone();
    cx.background_spawn(async move { write_keymap(&path, &keymap) })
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
    let database = crate::workspace::database(this, cx)?;
    let path = keymap_path(this, cx)?;
    let (overrides, error) = match read_keymap(&path, cx).await {
        Ok(Some(keymap)) => (keymap, None),
        Ok(None) => (migrate(&database, &path, cx).await?, None),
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

async fn load_keymap(
    this: &WeakEntity<Workspace>,
    database: &Database,
    cx: &mut AsyncApp,
) -> Result<kg_domain::Keymap> {
    let path = keymap_path(this, cx)?;
    match read_keymap(&path, cx).await? {
        Some(keymap) => Ok(keymap),
        None => migrate(database, &path, cx).await,
    }
}

// The settings row is read once to write the file, then deleted, so a deleted file means defaults.
async fn migrate(database: &Database, path: &Path, cx: &mut AsyncApp) -> Result<kg_domain::Keymap> {
    let value = database.call(|store| store.setting(KEYMAP)).await?;
    let keymap = kg_domain::Keymap::from_setting(value)
        .map_err(|error| OpError::Failed(error.to_string()))?;
    let written = path.to_owned();
    let saved = keymap.clone();
    cx.background_spawn(async move { write_keymap(&written, &saved) })
        .await?;
    database.call(|store| store.delete_setting(KEYMAP)).await?;
    Ok(keymap)
}

/// The keymap file, or None when it does not exist yet.
fn read_keymap(
    path: &Path,
    cx: &mut AsyncApp,
) -> impl std::future::Future<Output = Result<Option<kg_domain::Keymap>>> {
    let path = path.to_owned();
    cx.background_spawn(async move { read_keymap_file(&path) })
}

/// The most a keymap file may hold. A larger file is a mistake and would be read on a timer.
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

fn write_keymap(path: &Path, keymap: &kg_domain::Keymap) -> Result<()> {
    let mut text = serde_json::to_string_pretty(keymap)?;
    text.push('\n');
    let temp = path.with_extension("json.tmp");
    let written = std::fs::write(&temp, text).and_then(|()| std::fs::rename(&temp, path));
    if written.is_err() {
        _ = std::fs::remove_file(&temp);
    }
    Ok(written?)
}

fn sequence(key: &str, context: KeyContext) -> Result<String> {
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

/// A fixed key belongs to the OS or the window in every context, so a deeper surface can never
/// take it.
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

/// Every built-in's saved override or its default for `platform`, in its own context. An empty
/// chord is left out, and a saved chord the machine cannot read falls back to the default, as the
/// window does. Fixed keys are separate: no context can take one.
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

/// The first saved key in `keymap` a fixed key owns, named by that fixed key.
fn fixed_collision(keymap: &kg_domain::Keymap, platform: KeyPlatform) -> Option<String> {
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

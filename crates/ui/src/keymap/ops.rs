use std::collections::BTreeSet;
use std::future::Future;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use kg_core::{KeymapAction, Shortcut, expand_secondary};
use kg_core::{Runtime, WorkspaceHandle};
use kg_domain::{
    KEYMAP_VERSION, KeyContext, KeyPlatform, KeymapOp, OpError, OpResult, PluginKeymap,
};

use super::store::{
    collisions, fixed_collision, keymap_conflict, load_keymap, runtime, save_keymap, sequence,
    write_keymap,
};

type Result<T> = std::result::Result<T, OpError>;

pub(crate) fn run(
    handle: WorkspaceHandle,
    op: KeymapOp,
) -> Pin<Box<dyn Future<Output = Result<OpResult>> + Send + 'static>> {
    Box::pin(async move { dispatch(&handle, op).await })
}

async fn dispatch(handle: &WorkspaceHandle, op: KeymapOp) -> Result<OpResult> {
    match op {
        KeymapOp::Get => {
            let mut value = serde_json::to_value(load_keymap(handle).await?)?;
            let OpResult::Setting(plugins) = handle.plugin_keymap(PluginKeymap::Get).await? else {
                return Err(OpError::Failed("plugin shortcuts could not be read".into()));
            };
            value["plugins"] = plugins;
            Ok(OpResult::Setting(value))
        }
        KeymapOp::Export { path } => {
            let keymap = load_keymap(handle).await?;
            if let Some(path) = path {
                let runtime = runtime(handle)?;
                let written = path.clone();
                runtime
                    .spawn_blocking(move || write_keymap(&written, &keymap))
                    .await?;
                Ok(OpResult::Files(vec![path]))
            } else {
                Ok(OpResult::Setting(serde_json::to_value(keymap)?))
            }
        }
        KeymapOp::Import { file, force } => import(handle, file, force).await,
        KeymapOp::Check { platform } => {
            let platform = platform.unwrap_or_else(KeyPlatform::host);
            let collisions = collisions(&load_keymap(handle).await?, platform);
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
                handle.plugin_keymap(op).await
            }
            KeymapAction::BuiltIn(shortcut) => {
                set_built_in(handle, shortcut, &key, reset, replace).await
            }
        },
        KeymapOp::Remove { action } => match KeymapAction::parse(&action)? {
            KeymapAction::Plugin { .. } => {
                handle.plugin_keymap(PluginKeymap::Remove { action }).await
            }
            KeymapAction::BuiltIn(shortcut) => {
                let mut overrides = load_keymap(handle).await?;
                overrides.unbind(shortcut.name.to_owned(), shortcut.scope.context());
                store_keymap(handle, &overrides).await
            }
        },
        KeymapOp::Reset { context } => {
            let mut overrides = load_keymap(handle).await?;
            match context {
                Some(context) => overrides.reset_context(context),
                None => overrides.clear(),
            }
            store_keymap(handle, &overrides).await
        }
    }
}

async fn set_built_in(
    handle: &WorkspaceHandle,
    shortcut: &Shortcut,
    key: &str,
    reset: bool,
    replace: bool,
) -> Result<OpResult> {
    let context = shortcut.scope.context();
    let mut overrides = load_keymap(handle).await?;
    if reset {
        overrides.reset(shortcut.name);
    } else {
        let key = sequence(key, context)?;
        let mut conflict = keymap_conflict(shortcut.name, &key, &overrides, KeyPlatform::host());
        if conflict.is_none() && context.can_overlap(KeyContext::Window) {
            conflict = plugin_conflict(handle, &key).await?;
        }
        if let Some(owner) = conflict {
            if !replace {
                return Err(OpError::Conflict(owner));
            }
            if kg_core::FIXED_KEYS.iter().any(|key| key.name == owner) {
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
    store_keymap(handle, &overrides).await
}

async fn plugin_conflict(handle: &WorkspaceHandle, key: &str) -> Result<Option<String>> {
    let keys = key.split_whitespace().map(str::to_owned).collect();
    let OpResult::Text(owner) = handle
        .plugin_keymap(PluginKeymap::Conflict { keys })
        .await?
    else {
        return Err(OpError::Failed("plugin shortcuts could not be read".into()));
    };
    Ok((!owner.is_empty()).then_some(owner))
}

async fn import(handle: &WorkspaceHandle, file: Option<PathBuf>, force: bool) -> Result<OpResult> {
    let path = file.ok_or_else(|| OpError::Invalid("give a keymap file".into()))?;
    let runtime = runtime(handle)?;
    let text = read_import(&path, &runtime).await?;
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
    let current = load_keymap(handle).await?;
    let diff = changes(&current, &imported, platform);
    save_keymap(handle, &imported).await?;
    Ok(OpResult::Warnings(diff))
}

#[expect(
    clippy::disallowed_types,
    reason = "desktop client-local keymap import reads the chosen JSON file"
)]
async fn read_import(path: &Path, runtime: &Runtime) -> Result<String> {
    let path = path.to_owned();
    runtime
        .spawn_blocking(move || {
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

async fn store_keymap(handle: &WorkspaceHandle, overrides: &kg_domain::Keymap) -> Result<OpResult> {
    save_keymap(handle, overrides).await?;
    Ok(OpResult::Setting(
        serde_json::json!({ "ok": true, "version": KEYMAP_VERSION }),
    ))
}

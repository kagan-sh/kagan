use std::collections::BTreeSet;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use gpui::{AsyncApp, WeakEntity};
use kg_domain::{
    KEYMAP_VERSION, KeyContext, KeyPlatform, KeymapAction, KeymapOp, OpError, OpResult,
    PluginKeymap, Shortcut, expand_secondary,
};

use super::keymap::{
    collisions, fixed_collision, keymap_conflict, load_keymap, save_keymap, sequence, write_keymap,
};
use crate::host::database::Result;
use crate::runtime::Runtime;
use crate::{PluginRequest, Workspace};

pub(crate) async fn keymap(
    this: &WeakEntity<Workspace>,
    op: KeymapOp,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    match op {
        KeymapOp::Get => {
            let mut value = serde_json::to_value(load_keymap(this, cx).await?)?;
            let OpResult::Setting(plugins) =
                crate::workspace::forward(this, PluginRequest::Keymap(PluginKeymap::Get), cx)
                    .await?
            else {
                return Err(OpError::Failed("plugin shortcuts could not be read".into()));
            };
            value["plugins"] = plugins;
            Ok(OpResult::Setting(value))
        }
        KeymapOp::Export { path } => {
            let keymap = load_keymap(this, cx).await?;
            if let Some(path) = path {
                let runtime = crate::workspace::runtime(this, cx)?;
                let written = path.clone();
                runtime
                    .spawn_blocking(move || write_keymap(&written, &keymap))
                    .await?;
                Ok(OpResult::Files(vec![path]))
            } else {
                Ok(OpResult::Setting(serde_json::to_value(keymap)?))
            }
        }
        KeymapOp::Import { file, force } => import(this, file, force, cx).await,
        KeymapOp::Check { platform } => {
            let platform = platform.unwrap_or_else(KeyPlatform::host);
            let collisions = collisions(&load_keymap(this, cx).await?, platform);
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
                crate::workspace::forward(this, PluginRequest::Keymap(op), cx).await
            }
            KeymapAction::BuiltIn(shortcut) => {
                set_built_in(this, shortcut, &key, reset, replace, cx).await
            }
        },
        KeymapOp::Remove { action } => match KeymapAction::parse(&action)? {
            KeymapAction::Plugin { .. } => {
                crate::workspace::forward(
                    this,
                    PluginRequest::Keymap(PluginKeymap::Remove { action }),
                    cx,
                )
                .await
            }
            KeymapAction::BuiltIn(shortcut) => {
                let mut overrides = load_keymap(this, cx).await?;
                overrides.unbind(shortcut.name.to_owned(), shortcut.scope.context());
                store_keymap(this, &overrides, cx).await
            }
        },
        KeymapOp::Reset { context } => {
            let mut overrides = load_keymap(this, cx).await?;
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
    shortcut: &Shortcut,
    key: &str,
    reset: bool,
    replace: bool,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let context = shortcut.scope.context();
    let mut overrides = load_keymap(this, cx).await?;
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
    let OpResult::Text(owner) = crate::workspace::forward(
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
    file: Option<PathBuf>,
    force: bool,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let path = file.ok_or_else(|| OpError::Invalid("give a keymap file".into()))?;
    let runtime = crate::workspace::runtime(this, cx)?;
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
    let current = load_keymap(this, cx).await?;
    let diff = changes(&current, &imported, platform);
    save_keymap(this, &imported, cx).await?;
    Ok(OpResult::Warnings(diff))
}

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

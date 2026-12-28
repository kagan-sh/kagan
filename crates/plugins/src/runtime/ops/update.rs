use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::runtime::host::PluginHostHandle;
use kg_core::Requester;
use kg_domain::{GIT_SOURCE, OpError, OpResult, OutdatedPlugin, Plugin, PluginId, ThreadId};

use crate::Result;
use crate::host::record;
use crate::manifest::{Grant, approved};
use crate::source::{Fetched, Named, Source, checkout, fetch, origin, redact, remote_commit};

use super::approve::approve;
use super::install::keep;

fn git_records(host: &PluginHostHandle) -> Vec<Plugin> {
    let state = host.read(&());
    state
        .records
        .values()
        .filter(|record| matches!(Source::parse(&record.source), Ok(Source::Git { .. })))
        .cloned()
        .collect()
}

fn plugin_names(host: &PluginHostHandle) -> BTreeMap<PluginId, String> {
    host.read(&())
        .status()
        .iter()
        .map(|status| (status.id.clone(), status.name.as_str().to_owned()))
        .collect()
}

struct Target {
    source: Source,
    subfolder: Option<PathBuf>,
}

impl Target {
    fn of(record: &Plugin, plugins: &Path) -> Result<Self> {
        let source = Source::parse(&record.source)?;
        Ok(Self {
            subfolder: installed_subfolder(record, plugins),
            source,
        })
    }

    fn text(&self) -> String {
        match &self.source {
            Source::Git { url, reference } => format!("{GIT_SOURCE}{url}@{reference}"),
            Source::Local(path) => path.display().to_string(),
        }
    }
}

async fn latest(host: &PluginHostHandle, target: &Target) -> Result<Fetched> {
    let data_dir = host.read(&()).data_dir.clone();
    let plugins = kg_core::plugins_dir(&data_dir);
    let source = target.source.clone();
    let subfolder = target.subfolder.clone();
    host.spawn_blocking(move || {
        let (_keep, never) = async_channel::bounded::<()>(1);
        fetch(&source, subfolder.as_deref(), &plugins, &data_dir, &never)
    })
    .await
}

fn installed_subfolder(record: &Plugin, plugins: &Path) -> Option<PathBuf> {
    let commit = record.commit.as_ref()?;
    record
        .root
        .strip_prefix(checkout(plugins, &record.id, commit))
        .ok()
        .filter(|path| !path.as_os_str().is_empty())
        .map(Path::to_path_buf)
}

pub(in crate::runtime::ops) async fn outdated(host: &PluginHostHandle) -> Result<OpResult> {
    let names = plugin_names(host);
    let mut plugins = Vec::new();
    let mut failed = Vec::new();
    let runtime = host.runtime();
    for record in git_records(host) {
        let Ok(source) = Source::parse(&record.source) else {
            continue;
        };
        let Source::Git { url, reference } = source else {
            continue;
        };
        let installed = record.commit.clone();
        let (_keep, never) = async_channel::bounded::<()>(1);
        let checked = runtime
            .spawn_blocking(move || remote_commit(&url, &reference, installed.as_deref(), &never))
            .await;
        match checked {
            Ok(Named::Commit(latest)) if Some(&latest) != record.commit.as_ref() => {
                plugins.push(OutdatedPlugin {
                    id: record.id.clone(),
                    name: names
                        .get(&record.id)
                        .cloned()
                        .unwrap_or_else(|| record.id.0.clone()),
                    current: record.commit.clone().unwrap_or_default(),
                    latest,
                });
            }
            Ok(_) => {}
            Err(error) => failed.push(redact(&format!("{}: {error}", record.id))),
        }
    }
    Ok(OpResult::Outdated { plugins, failed })
}

pub(in crate::runtime::ops) async fn update_all(host: &PluginHostHandle) -> Result<OpResult> {
    let data_dir = host.read(&()).data_dir.clone();
    let plugins = kg_core::plugins_dir(&data_dir);
    let mut updated = Vec::new();
    let mut failed = Vec::new();
    let mut needs_approval = Vec::new();
    for record in git_records(host) {
        let target = match Target::of(&record, &plugins) {
            Ok(target) => target,
            Err(error) => {
                failed.push(redact(&format!("{}: {error}", record.id)));
                continue;
            }
        };
        let fetched = match latest(host, &target).await {
            Ok(fetched) => fetched,
            Err(error) => {
                failed.push(redact(&format!("{}: {error}", record.id)));
                continue;
            }
        };
        if fetched.commit == record.commit {
            continue;
        }
        if fetched.discovered.manifest.id != record.id {
            failed.push(format!("{}: the ref now holds another plugin", record.id));
            continue;
        }
        let grant = Grant::of(&fetched.discovered.manifest);
        match approved(&record) {
            Ok(previous) if grant.within(&previous) => {}
            Ok(_) => {
                needs_approval.push(record.id.clone());
                continue;
            }
            Err(error) => {
                failed.push(redact(&format!("{}: {error}", record.id)));
                continue;
            }
        }
        match keep(host, fetched, target.text(), grant, &plugins, false).await {
            Ok(_) => updated.push(record.id.clone()),
            Err(error) => failed.push(redact(&format!("{}: {error}", record.id))),
        }
    }
    Ok(OpResult::Updated {
        updated,
        failed,
        needs_approval,
    })
}

pub(in crate::runtime::ops) async fn update(
    host: &PluginHostHandle,
    id: &PluginId,
    thread_id: Option<ThreadId>,
    requester: Option<Requester>,
) -> Result<OpResult> {
    let record = record(host, id, host)?;
    let data_dir = host.read(&()).data_dir.clone();
    let plugins = kg_core::plugins_dir(&data_dir);
    let target = Target::of(&record, &plugins)?;
    let source = target.text();
    let fetched = latest(host, &target).await?;
    let manifest = &fetched.discovered.manifest;
    if manifest.id != *id {
        return Err(OpError::Invalid(format!(
            "{} now holds plugin {}, not {id}",
            source, manifest.id
        )));
    }
    let grant = Grant::of(manifest);
    let approved = approved(&record)?;
    let within = grant.within(&approved);
    if within && fetched.commit.is_some() && fetched.commit == record.commit {
        return Ok(OpResult::Done);
    }
    if !within {
        approve(
            host,
            thread_id.as_ref(),
            requester,
            format!("Update {} to {} ({id})?", manifest.name, manifest.version),
            Some(origin(&source, &fetched.root, fetched.commit.as_deref())),
            grant.added(&approved),
            "Approve",
        )
        .await?;
    }
    keep(host, fetched, source, grant, &plugins, false).await
}

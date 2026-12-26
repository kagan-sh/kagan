use std::path::Path;
use std::sync::{Arc, Mutex};

use kg_core::{Runtime, WorkspaceHandle};
use kg_domain::{OpError, PluginId};
use serde_json::{Map, Value};

use crate::area::to_host;
use crate::manifest::{Area, Grant};
use crate::module::{HostArguments, HostError, HostModule, HostValue};

pub(crate) struct Bound<'a> {
    pub grant: &'a Grant,
    pub root: &'a Path,
    pub files: &'a crate::files::Held,
    pub processes: &'a Arc<crate::process::Processes>,
    pub downloads: Arc<crate::downloads::Network>,
    pub watcher: &'a kg_watch::Watcher,
    pub watches: &'a crate::runtime::watch::Watches,
    pub sidecar: &'a crate::sidecar::Sidecar,
    pub workspace: WorkspaceHandle,
    pub runtime: Runtime,
}

pub(crate) struct Values {
    pub settings: Arc<Mutex<Map<String, Value>>>,
    pub secrets: crate::secret::Store,
    pub status: Option<crate::authoring::contributions::StatusContribution>,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gate {
    Always,
    Area(Area),
    Downloads,
    Sidecar,
}

impl Gate {
    pub(crate) fn allowed(self, powers: &crate::manifest::Powers) -> bool {
        match self {
            Self::Always => true,
            Self::Area(area) => powers.areas.contains(&area),
            Self::Downloads => !powers.downloads.is_empty(),
            Self::Sidecar => !powers.sidecar.is_empty(),
        }
    }

    pub(crate) fn requirement(self) -> Option<String> {
        match self {
            Self::Always => None,
            Self::Area(area) => Some(format!(
                "needs powers.areas to include {} in kagan.json",
                serde_json::to_string(&area).unwrap_or_default()
            )),
            Self::Downloads => Some("needs powers.downloads in kagan.json".into()),
            Self::Sidecar => Some("needs powers.sidecar in kagan.json".into()),
        }
    }
}

pub(crate) fn modules(
    id: &PluginId,
    values: Values,
    jobs: &Arc<crate::jobs::Jobs>,
    bound: Option<&Bound<'_>>,
    data: &Path,
) -> Vec<(Gate, HostModule)> {
    let process = match bound {
        Some(bound) => crate::process::module(
            bound.processes,
            bound.grant,
            bound.root,
            data,
            &bound.workspace,
            &bound.runtime,
        ),
        None => HostModule::new("kagan/process").declarations(crate::process::DECLARATIONS),
    };
    let downloads = match bound {
        Some(bound) => crate::downloads::module(&bound.downloads, bound.grant, &bound.files.data),
        None => HostModule::new("kagan/downloads").declarations(crate::downloads::DECLARATIONS),
    };
    let sidecar = match bound {
        Some(bound) => crate::sidecar::module(bound.sidecar),
        None => HostModule::new("kagan/sidecar").declarations(crate::sidecar::DECLARATIONS),
    };
    let files = crate::files::module(
        bound.map(|bound| &bound.files.read),
        bound.map(|bound| (bound.watcher, bound.watches)),
        data,
    );
    let status = values.status.clone();
    let generation = values.generation;
    let secrets = values.secrets.clone();
    let filesystem = crate::fs::module(bound.map(|bound| bound.files));
    vec![
        (Gate::Always, jobs.module()),
        (Gate::Always, crate::page::module(id)),
        (
            Gate::Always,
            crate::ui_host::extend(host(id, values), id, status.as_ref(), &secrets, generation),
        ),
        (Gate::Always, filesystem),
        (Gate::Always, files),
        (Gate::Area(Area::Process), process),
        (Gate::Downloads, downloads),
        (Gate::Sidecar, sidecar),
        (Gate::Area(Area::Threads), crate::threads::module(id)),
        (Gate::Area(Area::Chat), crate::chat::module(id)),
        (
            Gate::Area(Area::Database),
            crate::database::module(&data.join("database.sqlite3")),
        ),
        (Gate::Area(Area::Browser), crate::browser::module()),
        (Gate::Area(Area::Programs), crate::programs::module(data)),
    ]
}

pub(crate) fn host(id: &PluginId, values: Values) -> HostModule {
    let named = id.0.clone();
    let (logged, read, caller) = (id.clone(), id.clone(), id.clone());
    let Values {
        settings,
        secrets,
        generation,
        ..
    } = values;
    let hidden = secrets.clone();
    let owned = id.clone();
    HostModule::new("kagan/host")
        .declarations(
            "export function pluginId(): string;\n\
             export function log(level: \"debug\" | \"info\" | \"warn\" | \"error\", message: string): void;\n\
             /** Each declared setting by key. A `secret` setting is its text, or null until a person sets it. */\n\
             export function settings(): Record<string, unknown>;\n\
             /** Runs `name`, which another plugin lists in its `exports`, and resolves to its reply. */\n\
             export function call(plugin: string, name: string, input?: unknown): Promise<unknown>;",
        )
        .async_function("call", move |arguments| {
            crate::call::call(arguments, &caller)
        })
        .function("pluginId", move |_| Ok(named.as_str().into()))
        .function("log", move |arguments| {
            crate::runtime::tasks::with_live(&owned, generation, || {
                write_log(&hidden, &logged, arguments)
            })?
        })
        .function("settings", move |_| {
            let mut values = kg_process::lock(&settings).clone();
            for (key, secret) in secrets.texts(&read) {
                values.insert(key, secret.into());
            }
            Ok(to_host(Value::Object(values)))
        })
}

fn write_log(
    secrets: &crate::secret::Store,
    plugin: &PluginId,
    arguments: &HostArguments,
) -> Result<HostValue, HostError> {
    let level: crate::Level = arguments
        .string(0)?
        .parse()
        .map_err(|error: OpError| HostError::new(error.to_string()))?;
    secrets
        .log(plugin, level, arguments.string(1)?)
        .map_err(|error| HostError::new(error.to_string()))?;
    Ok(HostValue::Null)
}

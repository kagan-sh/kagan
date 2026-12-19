use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::fetch::{
    Clipboard, Download, Env, Fetch, FetchKind, Method, Powers, Program, ProgramSource, Sidecar,
};
use super::{Manifest, Scope, Setting};

/// The command a click on the strip line runs, as the install screen names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StatusCommand {
    pub(crate) id: String,
    pub(crate) title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ToolGrant {
    pub(crate) name: String,
    pub(crate) scope: Scope,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Grant {
    #[serde(default)]
    pub(crate) powers: Powers,
    #[serde(default)]
    pub(crate) folders: BTreeMap<String, String>,
    /// The folder a person approved for each folder setting, canonical.
    #[serde(default)]
    pub(crate) paths: BTreeMap<String, std::path::PathBuf>,
    #[serde(default)]
    pub(crate) page_store: bool,
    #[serde(default)]
    pub(crate) instruct: bool,
    #[serde(default)]
    pub(crate) skills: bool,
    /// Each schedule id with its interval in minutes.
    #[serde(default)]
    pub(crate) schedules: BTreeMap<String, u32>,
    /// The approved title of this plugin's activity strip item.
    #[serde(default)]
    pub(crate) status: Option<String>,
    /// The approved command the strip item runs when the person clicks it.
    #[serde(default)]
    pub(crate) status_command: Option<StatusCommand>,
    #[serde(default)]
    pub(crate) tools: Vec<ToolGrant>,
    #[serde(default)]
    pub(crate) text_hash: Option<String>,
}

impl Grant {
    pub(crate) fn of(manifest: &Manifest) -> Self {
        Self {
            powers: manifest.powers.clone(),
            folders: manifest
                .settings
                .iter()
                .filter_map(|(key, setting)| match setting {
                    Setting::Folder { title } => Some((key.clone(), title.clone())),
                    Setting::String { .. }
                    | Setting::Boolean { .. }
                    | Setting::Number { .. }
                    | Setting::Select { .. }
                    | Setting::Project { .. }
                    | Setting::Provider { .. }
                    | Setting::Secret { .. } => None,
                })
                .collect(),
            paths: BTreeMap::new(),
            page_store: manifest.ui.panels.iter().any(|panel| panel.store),
            instruct: manifest.instruct,
            skills: !manifest.skills.is_empty(),
            schedules: manifest
                .schedules
                .iter()
                .map(|schedule| (schedule.id.clone(), schedule.every))
                .collect(),
            status: manifest
                .ui
                .status
                .as_ref()
                .map(|status| status.title.clone()),
            status_command: manifest
                .ui
                .status
                .as_ref()
                .and_then(|status| status.command.as_deref())
                .and_then(|id| manifest.commands.iter().find(|command| command.id == id))
                .map(|command| StatusCommand {
                    id: command.id.clone(),
                    title: command.title.clone(),
                }),
            tools: manifest
                .tools
                .iter()
                .map(|tool| ToolGrant {
                    name: tool.name.clone(),
                    scope: tool.scope,
                })
                .collect(),
            text_hash: manifest.text_hash.clone(),
        }
    }

    pub(crate) fn keep_paths(&mut self, approved: &Self) {
        self.paths = approved
            .paths
            .iter()
            .filter(|(key, _)| self.folders.contains_key(*key))
            .map(|(key, path)| (key.clone(), path.clone()))
            .collect();
    }

    /// What both grants allow, keeping `self`'s approved folder paths.
    pub(crate) fn intersect(&self, other: &Self) -> Self {
        let (mine, theirs) = (&self.powers, &other.powers);
        let folders: BTreeMap<String, String> = self
            .folders
            .iter()
            .filter(|(key, _)| other.folders.contains_key(*key))
            .map(|(key, title)| (key.clone(), title.clone()))
            .collect();
        Self {
            powers: Powers {
                run: theirs
                    .run
                    .iter()
                    .filter(|program| mine.run.iter().any(|approved| program.within(approved)))
                    .cloned()
                    .collect(),
                fetch: mine
                    .fetch
                    .iter()
                    .filter_map(|fetch| {
                        let other = theirs
                            .fetch
                            .iter()
                            .find(|other| other.host.eq_ignore_ascii_case(&fetch.host))?;
                        let methods: BTreeSet<Method> = fetch
                            .methods
                            .intersection(&other.methods)
                            .copied()
                            .collect();
                        (!methods.is_empty()).then(|| Fetch {
                            host: fetch.host.clone(),
                            methods,
                        })
                    })
                    .collect(),
                downloads: theirs
                    .downloads
                    .iter()
                    .filter_map(|asked| {
                        mine.downloads.iter().find_map(|approved| {
                            asked
                                .host
                                .eq_ignore_ascii_case(&approved.host)
                                .then(|| Download {
                                    host: asked.host.clone(),
                                    max_bytes: asked.max_bytes.min(approved.max_bytes),
                                })
                        })
                    })
                    .collect(),
                clipboard: Clipboard {
                    read: mine.clipboard.read && theirs.clipboard.read,
                    write: mine.clipboard.write && theirs.clipboard.write,
                },
                areas: mine.areas.intersection(&theirs.areas).copied().collect(),
                calls: mine.calls.intersection(&theirs.calls).cloned().collect(),
                read: theirs
                    .read
                    .iter()
                    .filter(|entry| mine.read.iter().any(|approved| approved == *entry))
                    .cloned()
                    .collect(),
                open_url: mine.open_url && theirs.open_url,
                sidecar: intersect_sidecar(&mine.sidecar, &theirs.sidecar),
            },
            paths: self
                .paths
                .iter()
                .filter(|(key, _)| folders.contains_key(*key))
                .map(|(key, path)| (key.clone(), path.clone()))
                .collect(),
            folders,
            page_store: self.page_store && other.page_store,
            instruct: self.instruct && other.instruct,
            skills: self.skills && other.skills,
            schedules: self
                .schedules
                .iter()
                .filter(|(id, every)| other.schedules.get(*id) == Some(every))
                .map(|(id, every)| (id.clone(), *every))
                .collect(),
            status: self.status.clone().filter(|_| self.status == other.status),
            status_command: self
                .status_command
                .clone()
                .filter(|_| self.status_command == other.status_command),
            tools: self
                .tools
                .iter()
                .filter(|tool| other.tools.contains(tool))
                .cloned()
                .collect(),
            text_hash: if self.text_hash == other.text_hash {
                self.text_hash.clone()
            } else {
                None
            },
        }
    }

    /// Whether everything this asks for was already approved in `approved`.
    pub(crate) fn within(&self, approved: &Self) -> bool {
        let (new, old) = (&self.powers, &approved.powers);
        new.run
            .iter()
            .all(|program| old.run.iter().any(|approved| program.within(approved)))
            && new
                .sidecar
                .iter()
                .all(|asked| old.sidecar.iter().any(|approved| asked.within(approved)))
            && new.fetch.iter().all(|fetch| {
                old.fetch.iter().any(|had| {
                    had.host.eq_ignore_ascii_case(&fetch.host)
                        && fetch.methods.is_subset(&had.methods)
                })
            })
            && new.downloads.iter().all(|asked| {
                old.downloads.iter().any(|had| {
                    had.host.eq_ignore_ascii_case(&asked.host) && asked.max_bytes <= had.max_bytes
                })
            })
            && (!new.clipboard.read || old.clipboard.read)
            && (!new.clipboard.write || old.clipboard.write)
            && (!new.open_url || old.open_url)
            && new.areas.is_subset(&old.areas)
            && new.calls.is_subset(&old.calls)
            && new
                .read
                .iter()
                .all(|entry| old.read.iter().any(|approved| approved == entry))
            && self
                .folders
                .keys()
                .all(|key| approved.folders.contains_key(key))
            && (!self.page_store || approved.page_store)
            && (!self.instruct || approved.instruct)
            && (!self.skills || approved.skills)
            && self
                .schedules
                .iter()
                .all(|(id, every)| approved.schedules.get(id) == Some(every))
            && (self.status.is_none() || self.status == approved.status)
            && (self.status_command.is_none() || self.status_command == approved.status_command)
            && self.tools.iter().all(|tool| approved.tools.contains(tool))
            && (self.text_hash.is_none() || self.text_hash == approved.text_hash)
    }

    /// The lines `approved` did not have; all lines when only details changed.
    pub(crate) fn added(&self, approved: &Self) -> Vec<String> {
        let old = approved.lines();
        let lines = self.lines();
        let new: Vec<String> = lines
            .iter()
            .filter(|line| !old.contains(line))
            .cloned()
            .collect();
        if new.is_empty() { lines } else { new }
    }

    /// The install screen, one plain line per power.
    pub(crate) fn lines(&self) -> Vec<String> {
        let powers = &self.powers;
        let mut lines = Vec::new();
        for program in &powers.run {
            lines.push(program_line(program));
        }
        for entry in &powers.sidecar {
            let ports = entry
                .ports
                .iter()
                .map(u16::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let mut line = format!(
                "keeps {} running from its own data folder while kagan is open (ports {ports})",
                entry.program
            );
            push_sets(&mut line, &entry.allow_env);
            line.push_str(", with your files and this app's access");
            lines.push(line);
        }
        for download in &powers.downloads {
            lines.push(format!(
                "downloads files from {} (up to {})",
                download.host,
                megabytes(download.max_bytes)
            ));
        }
        let mut local_ports = BTreeSet::new();
        for fetch in &powers.fetch {
            let methods = fetch
                .methods
                .iter()
                .map(|method| method.name())
                .collect::<Vec<_>>()
                .join(", ");
            match fetch.kind() {
                Ok(FetchKind::Loopback { port, .. }) => {
                    if local_ports.insert(port) {
                        lines.push(format!("talks to programs on this computer (port {port})"));
                    }
                }
                _ => lines.push(format!("talks to {} ({methods})", fetch.host)),
            }
        }
        if powers.clipboard.read {
            lines.push("reads your clipboard".into());
        }
        if powers.clipboard.write {
            lines.push("writes to your clipboard".into());
        }
        for folder in &powers.read {
            lines.push(format!("reads {folder}"));
        }
        for area in &powers.areas {
            lines.push(area.phrase().into());
        }
        for plugin in &powers.calls {
            lines.push(format!("asks the {} plugin to do work for it", plugin.0));
        }
        for title in self.folders.values() {
            lines.push(format!("reads a folder you choose ({title})"));
        }
        if self.page_store {
            lines.push("keeps page data on macOS 14 or later".into());
        }
        for tool in &self.tools {
            lines.push(tool_line(tool));
        }
        if self.instruct {
            lines.push("adds instructions to a thread's program".into());
        }
        if self.skills {
            lines.push("adds skills an agent can load".into());
        }
        if powers.open_url {
            lines.push("opens links in your browser".into());
        }
        for every in self.schedules.values() {
            let unit = if *every == 1 { "minute" } else { "minutes" };
            lines.push(format!(
                "runs on its own every {every} {unit} while kagan is open"
            ));
        }
        if let Some(title) = &self.status {
            lines.push(format!(
                "starts with kagan to show {title} in the activity strip"
            ));
        }
        if let Some(command) = &self.status_command {
            lines.push(format!("clicking that line runs {}", command.title));
        }
        lines
    }
}

fn tool_line(tool: &ToolGrant) -> String {
    match tool.scope {
        Scope::All => format!("adds tool {} that every agent sees", tool.name),
        Scope::Tagged => format!("adds tool {} that agents on tagged threads see", tool.name),
    }
}

fn program_line(program: &Program) -> String {
    let mut line = format!("runs {}", program.name);
    if matches!(program.from, ProgramSource::Data) {
        line.push_str(" from its own data folder");
    }
    push_sets(&mut line, &program.allow_env);
    match program.env {
        Some(Env::Inherit) => {
            line.push_str(" with your environment, your files and this app's access");
        }
        None => line.push_str(" with your files and this app's access"),
    }
    if program.runs_any_command() {
        line.push_str("; it can run any command as you");
    }
    line
}

fn intersect_sidecar(mine: &[Sidecar], theirs: &[Sidecar]) -> Vec<Sidecar> {
    theirs
        .iter()
        .filter_map(|asked| {
            let approved = mine
                .iter()
                .find(|approved| approved.program == asked.program)?;
            let ports = asked
                .ports
                .intersection(&approved.ports)
                .copied()
                .collect::<BTreeSet<_>>();
            let allow_env = asked
                .allow_env
                .intersection(&approved.allow_env)
                .cloned()
                .collect();
            (!ports.is_empty()).then(|| Sidecar {
                program: asked.program.clone(),
                ports,
                allow_env,
            })
        })
        .collect()
}

fn push_sets(line: &mut String, names: &BTreeSet<String>) {
    if names.is_empty() {
        return;
    }
    line.push_str(" (sets ");
    line.push_str(&names.iter().cloned().collect::<Vec<_>>().join(", "));
    line.push(')');
}

fn megabytes(max_bytes: u64) -> String {
    if max_bytes < 1024 * 1024 {
        return "< 1 MB".into();
    }
    format!("{} MB", max_bytes.div_ceil(1024 * 1024))
}

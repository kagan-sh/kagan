use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use kg_core::ThemeFile;
use kg_domain::PluginId;
use serde::{Deserialize, Serialize};

mod agent_text;
mod check;
mod check_powers;
mod cli;
pub(crate) mod fetch;
mod grant;
mod programs;
mod roots;
#[cfg(test)]
mod schema_freshness;
mod settings;

pub(crate) use check::read;

pub(crate) use fetch::{
    Area, Download, Env, Fetch, FetchKind, KG_REFUSAL, Powers, Program, ProgramSource, Sidecar,
    is_forbidden_child_env, is_kg,
};
#[cfg(test)]
pub(crate) use fetch::{LOCAL_FETCH_CAP, Method};
pub use fetch::{ViewGrant, ViewScheme};
#[cfg(any(test, feature = "test"))]
pub use grant::fixture_approved;
pub(crate) use grant::{Grant, approved};
pub(crate) use roots::{ReadRootError, inside, read_root};
pub(crate) use settings::Settings;
pub use settings::{AgentChoice, Setting};

pub(crate) const FILE: &str = "kagan.json";

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("cannot read it: {source}")]
    Read { source: std::io::Error },
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Version(#[from] kg_core::semver::Error),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Fetch(#[from] fetch::FetchError),
    #[error("{0}")]
    ReadRoot(#[from] ReadRootError),
    #[error("{0}")]
    Page(#[from] crate::page::Error),
    #[error("{0}")]
    Contributions(#[from] crate::contributions::Error),
    #[error("{0}")]
    Invalid(String),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    #[serde(default)]
    pub(crate) ui: crate::contributions::Contributions,
    pub(crate) id: PluginId,
    pub(crate) name: String,
    pub(crate) version: String,
    kagan: String,
    pub(crate) entry: String,
    #[serde(default)]
    pub(crate) icon: Option<PathBuf>,
    #[serde(default)]
    pub(crate) instructions: Option<String>,
    #[serde(default)]
    pub(crate) instruct: bool,
    #[serde(default)]
    pub(crate) powers: Powers,
    #[serde(default)]
    pub(crate) settings: Settings,
    #[serde(default)]
    pub(crate) tools: Vec<Tool>,
    #[serde(default)]
    pub(crate) cli: Vec<CliGroup>,
    #[serde(default)]
    pub(crate) skills: Vec<PathBuf>,
    #[serde(default)]
    pub(crate) commands: Vec<crate::command::Command>,
    #[serde(default)]
    pub(crate) events: BTreeSet<String>,
    #[serde(default)]
    pub(crate) schedules: Vec<Schedule>,
    #[serde(default)]
    themes: Vec<Theme>,
    #[serde(skip)]
    pub(crate) text_hash: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Schedule {
    pub(crate) id: String,
    pub(crate) every: u32,
}

pub(crate) const MAX_EVERY: u32 = 1440;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Theme {
    id: String,
    file: PathBuf,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CliGroup {
    pub(crate) name: String,
    pub(crate) commands: Vec<CliCommand>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CliCommand {
    pub(crate) name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) usage: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Tool {
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) input: PathBuf,
    pub(crate) scope: Scope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Scope {
    All,
    Tagged,
}

impl Manifest {
    /// The declared themes, read and checked, keyed `<plugin id>/<theme id>`.
    pub(crate) fn themes(&self, root: &Path) -> Result<Vec<(String, ThemeFile)>, Error> {
        let mut ids = BTreeSet::new();
        let mut themes = Vec::new();
        for theme in &self.themes {
            if !kg_domain::valid_theme_id(&theme.id) || !ids.insert(&theme.id) {
                return Err(Error::Invalid(format!(
                    "theme id {:?} must be unique and use only lowercase letters, digits and dashes",
                    theme.id
                )));
            }
            let named = |why: String| {
                Error::Invalid(format!(
                    "theme {} file {}: {why}",
                    theme.id,
                    theme.file.display()
                ))
            };
            let path = inside(root, &theme.file)
                .ok_or_else(|| named("must be a path inside the plugin".into()))?;
            let root = dunce::canonicalize(root).map_err(|error| named(error.to_string()))?;
            let path = dunce::canonicalize(path).map_err(|error| named(error.to_string()))?;
            if !path.starts_with(&root) {
                return Err(named("must stay inside the plugin".into()));
            }
            let file = ThemeFile::read(&path).map_err(|error| named(error.to_string()))?;
            themes.push((format!("{}/{}", self.id, theme.id), file));
        }
        Ok(themes)
    }

    fn shown(&self) -> impl Iterator<Item = &str> {
        let powers = &self.powers;
        [self.name.as_str(), self.version.as_str()]
            .into_iter()
            .chain(powers.run.iter().map(|program| program.name.as_str()))
            .chain(powers.sidecar.iter().map(|entry| entry.program.as_str()))
            .chain(powers.fetch.iter().map(|fetch| fetch.host.as_str()))
            .chain(
                powers
                    .downloads
                    .iter()
                    .map(|download| download.host.as_str()),
            )
            .chain(powers.read.iter().map(String::as_str))
            .chain(self.settings.values().map(Setting::title))
            .chain(self.ui.status.iter().map(|status| status.title.as_str()))
    }
}

#[cfg(test)]
mod tests;

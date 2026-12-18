use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use kg_domain::{OpError, PluginId, ThemeFile};
use serde::{Deserialize, Serialize};
use serde_json::Value;

mod agent_text;
mod check;
mod cli;
pub(crate) mod fetch;
mod grant;
mod programs;
mod roots;
mod settings;
pub(crate) use settings::schema_failure;

use check::check_setting_fields;

#[cfg(test)]
pub(crate) use fetch::Method;
pub(crate) use fetch::{
    Area, Download, Env, Fetch, FetchKind, KG_REFUSAL, LOCAL_FETCH_CAP, MAX_SIDECAR,
    MAX_SIDECAR_PORTS, Powers, Program, ProgramSource, Sidecar, is_forbidden_child_env, is_kg,
    parse_fetch_host,
};
pub use fetch::{ViewGrant, ViewScheme};
pub(crate) use grant::Grant;
pub(crate) use roots::{ReadRootError, inside, read_root};
pub(crate) use settings::Settings;
pub use settings::{AgentChoice, Setting};

pub(crate) const FILE: &str = "kagan.json";
pub const WEB_UI_SINCE: &str = "0.27.0";
pub const OLD_UI_SENTENCE: &str =
    "Made for kagan's old plugin UI. Update it to a version for kagan 0.27.0 or later.";

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("cannot read it: {source}")]
    Read { source: std::io::Error },
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Version(#[from] kg_domain::semver::Error),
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
    pub(crate) commands: Vec<crate::commands::Command>,
    #[serde(default)]
    pub(crate) events: BTreeSet<String>,
    #[serde(default)]
    pub(crate) schedules: Vec<Schedule>,
    #[serde(default)]
    pub(crate) exports: Vec<String>,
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

/// Reads and checks `kagan.json` in `root` without running plugin code.
pub(crate) fn read(root: &Path, data_dir: &Path) -> Result<Manifest, OpError> {
    let invalid = |error: Error| OpError::Invalid(format!("{FILE} in {}: {error}", root.display()));
    let text = std::fs::read_to_string(root.join(FILE))
        .map_err(|source| invalid(Error::Read { source }))?;
    let value: Value = serde_json::from_str(&text).map_err(|error| invalid(error.into()))?;
    let Value::Object(_) = &value else {
        return Err(invalid(Error::Invalid("must be a JSON object".into())));
    };
    check_setting_fields(&value).map_err(invalid)?;
    let mut manifest: Manifest =
        serde_json::from_value(value).map_err(|error| invalid(error.into()))?;
    for key in manifest
        .commands
        .iter_mut()
        .filter_map(|command| command.key.as_mut())
    {
        *key = crate::commands::checked_key(key, kg_domain::KeyPlatform::host())
            .map_err(|error| invalid(Error::Invalid(error.to_string())))?;
    }
    manifest.check(root, data_dir).map_err(invalid)?;
    manifest.text_hash = agent_text::hash(&manifest, root).map_err(invalid)?;
    Ok(manifest)
}

impl Manifest {
    pub(crate) fn outdated(&self) -> Option<String> {
        (!self.outdated_reasons().is_empty()).then(|| OLD_UI_SENTENCE.to_owned())
    }

    pub(crate) fn outdated_reasons(&self) -> Vec<String> {
        let mut reasons = Vec::new();
        for panel in &self.ui.panels {
            if panel.view.is_some() {
                reasons.push(format!(
                    "panel {} uses \"view\". {OLD_UI_SENTENCE}",
                    panel.id
                ));
            }
        }
        if self.ui.overlay.is_some() {
            reasons.push(format!("ui.overlay is removed. {OLD_UI_SENTENCE}"));
        }
        if self.ui.settings.is_some() {
            reasons.push(format!(
                "ui.settings as a view is removed. {OLD_UI_SENTENCE}"
            ));
        }
        if self.old_floor() {
            reasons.push(format!(
                "kagan {} is older than {WEB_UI_SINCE}. {OLD_UI_SENTENCE}",
                self.kagan
            ));
        }
        reasons
    }

    fn old_floor(&self) -> bool {
        floor_version(&self.kagan).is_some_and(|floor| {
            kg_domain::semver::Version::parse(WEB_UI_SINCE)
                .is_ok_and(|since| (floor.major, floor.minor) < (since.major, since.minor))
        })
    }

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

fn floor_version(requirement: &str) -> Option<kg_domain::semver::Version> {
    requirement
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')))
        .filter(|part| part.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .filter_map(|part| kg_domain::semver::Version::parse(part).ok())
        .min()
}

#[cfg(test)]
mod tests;

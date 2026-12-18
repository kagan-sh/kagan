use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use kg_domain::{OpError, PluginId, ThemeFile};
use serde::{Deserialize, Serialize};
use serde_json::Value;

mod agent_text;
mod cli;
pub(crate) mod fetch;
#[cfg(any(test, feature = "test"))]
mod fixture;
mod grant;
mod programs;
mod roots;
mod settings;
pub(crate) use settings::schema_failure;

#[cfg(test)]
pub(crate) use fetch::Method;
pub(crate) use fetch::{
    Area, Download, Env, Fetch, FetchKind, KG_REFUSAL, LOCAL_FETCH_CAP, MAX_SIDECAR,
    MAX_SIDECAR_PORTS, Powers, Program, ProgramSource, Sidecar, is_forbidden_child_env, is_kg,
    parse_fetch_host,
};
pub use fetch::{ViewGrant, ViewScheme};
#[cfg(any(test, feature = "test"))]
pub(crate) use fixture::agent_fields as fixture_agent_fields;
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

// Serde refuses an unknown field without naming the setting key, so the check runs on the raw JSON.
fn check_setting_fields(value: &Value) -> Result<(), Error> {
    let Some(settings) = value.get("settings").and_then(Value::as_object) else {
        return Ok(());
    };
    for (key, setting) in settings {
        let kind = setting.get("type").and_then(Value::as_str);
        if setting.get("multiline").is_some() && kind != Some("string") {
            return Err(Error::Invalid(if kind == Some("secret") {
                format!("setting {key} cannot be multiline; a secret is one line of text")
            } else {
                format!("setting {key}: multiline works on a string setting only")
            }));
        }
        if setting.get("schema").is_some() && !matches!(kind, Some("string" | "number")) {
            return Err(Error::Invalid(format!(
                "setting {key}: schema works on a string or number setting only"
            )));
        }
    }
    Ok(())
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
    manifest.text_hash = agent_text::hash(manifest.instructions.as_deref(), &manifest.skills, root)
        .map_err(invalid)?;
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
        if let Some(floor) = floor_version(&self.kagan)
            && let Ok(since) = kg_domain::semver::Version::parse(WEB_UI_SINCE)
            && (floor.major, floor.minor) < (since.major, since.minor)
        {
            reasons.push(format!(
                "kagan {} is older than {WEB_UI_SINCE}. {OLD_UI_SENTENCE}",
                self.kagan
            ));
        }
        reasons
    }

    fn check(&self, root: &Path, data_dir: &Path) -> Result<(), Error> {
        self.ui.check()?;
        for panel in &self.ui.panels {
            if let Some(web) = panel.web.as_deref() {
                crate::page::require_html(root, web)?;
            }
        }
        self.check_id()?;
        self.check_kagan()?;
        self.check_entry(root)?;
        self.check_skills(root)?;
        self.check_commands()?;
        cli::check(&self.cli)?;
        self.check_status_command()?;
        self.check_hotkeys()?;
        self.check_events()?;
        self.check_schedules()?;
        self.check_tools(root)?;
        self.check_options()?;
        let plugin_data = kg_core::plugin_data_dir(data_dir, &self.id);
        self.check_native(&plugin_data)?;
        self.check_fetch()?;
        self.check_sidecar(&plugin_data)?;
        self.check_downloads()?;
        self.check_exports()?;
        self.check_calls()?;
        self.check_read(data_dir)?;
        self.themes(root)?;
        self.shown().try_for_each(plain_line)
    }

    fn check_id(&self) -> Result<(), Error> {
        if !self.id.valid() {
            return Err(Error::Invalid(format!(
                "id {:?} must be reverse-DNS, as dev.example.name",
                self.id.0
            )));
        }
        Ok(())
    }

    fn check_kagan(&self) -> Result<(), Error> {
        let requires = kg_domain::semver::VersionReq::parse(&self.kagan)
            .map_err(|error| Error::Invalid(format!("kagan {:?}: {error}", self.kagan)))?;
        let running = kg_domain::semver::Version::parse(env!("CARGO_PKG_VERSION"))?;
        if !requires.matches(&running) {
            return Err(Error::Invalid(format!(
                "needs kagan {requires}; this is {running}"
            )));
        }
        Ok(())
    }

    fn check_entry(&self, root: &Path) -> Result<(), Error> {
        let path = inside(root, Path::new(&self.entry)).ok_or_else(|| {
            Error::Invalid(format!(
                "entry {:?} is not a file in the plugin",
                self.entry
            ))
        })?;
        if std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(Error::Invalid(format!(
                "entry {:?} must stay inside the plugin",
                self.entry
            )));
        }
        let root = dunce::canonicalize(root)
            .map_err(|error| Error::Invalid(format!("cannot read {}: {error}", root.display())))?;
        let target = dunce::canonicalize(&path).map_err(|_| {
            Error::Invalid(format!(
                "entry {:?} is not a file in the plugin",
                self.entry
            ))
        })?;
        if !target.starts_with(&root) || !target.is_file() {
            return Err(Error::Invalid(format!(
                "entry {:?} is not a file in the plugin",
                self.entry
            )));
        }
        Ok(())
    }

    fn check_status_command(&self) -> Result<(), Error> {
        let Some(id) = self
            .ui
            .status
            .as_ref()
            .and_then(|status| status.command.as_deref())
        else {
            return Ok(());
        };
        let plain = |text: &str| !text.chars().any(crate::strip::forbidden_status_char);
        match self.commands.iter().find(|command| command.id == id) {
            Some(command)
                if command.when == crate::commands::CommandWhen::Always
                    && plain(&command.id)
                    && plain(&command.title) =>
            {
                Ok(())
            }
            _ => Err(Error::Invalid(format!(
                "ui.status command {id:?} must name one of this plugin's commands, with \"when\": \"always\""
            ))),
        }
    }

    fn check_commands(&self) -> Result<(), Error> {
        let mut command_ids = BTreeSet::new();
        for command in &self.commands {
            if command.id.trim().is_empty()
                || command.title.trim().is_empty()
                || !command_ids.insert(&command.id)
            {
                return Err(Error::Invalid(
                    "commands need unique nonempty ids and titles".into(),
                ));
            }
            if command.header && command.when != crate::commands::CommandWhen::Thread {
                return Err(Error::Invalid("a header command needs when thread".into()));
            }
            if command.menu && command.when != crate::commands::CommandWhen::Thread {
                return Err(Error::Invalid("a menu command needs when thread".into()));
            }
            if command.prompt && command.when != crate::commands::CommandWhen::Thread {
                return Err(Error::Invalid("a prompt command needs when thread".into()));
            }
            if command.settings && command.when != crate::commands::CommandWhen::Always {
                return Err(Error::Invalid(
                    "a settings command needs when always".into(),
                ));
            }
            if command.settings && command.description.is_none() {
                return Err(Error::Invalid(
                    "a settings command needs a description".into(),
                ));
            }
            if command.description.as_ref().is_some_and(|description| {
                description.trim().is_empty()
                    || description.chars().count() > crate::commands::DESCRIPTION_CAP
                    || description.chars().any(kg_domain::unsafe_char)
            }) {
                return Err(Error::Invalid(format!(
                    "command {:?} description must be one plain line of at most {} characters",
                    command.id,
                    crate::commands::DESCRIPTION_CAP
                )));
            }
        }
        if self
            .commands
            .iter()
            .filter(|command| command.prompt)
            .count()
            > 4
        {
            return Err(Error::Invalid(
                "at most 4 prompt commands; give the others a key".into(),
            ));
        }
        Ok(())
    }

    fn check_hotkeys(&self) -> Result<(), Error> {
        if self.settings.contains_key(crate::commands::BINDINGS) {
            return Err(Error::Invalid(
                "$hotkeys is reserved for keyboard shortcuts".into(),
            ));
        }
        Ok(())
    }

    fn check_tools(&self, root: &Path) -> Result<(), Error> {
        let mut names = BTreeSet::new();
        for tool in &self.tools {
            if !tool_name(&tool.name) {
                return Err(Error::Invalid(format!(
                    "tool name {:?} must be 1 to 64 letters, digits, _ or -",
                    tool.name
                )));
            }
            if !names.insert(&tool.name) {
                return Err(Error::Invalid(format!(
                    "tool {} is declared twice",
                    tool.name
                )));
            }
            let joined = inside(root, &tool.input).ok_or_else(|| {
                Error::Invalid(format!(
                    "tool {} input {} must be a path inside the plugin",
                    tool.name,
                    tool.input.display()
                ))
            })?;
            if std::fs::symlink_metadata(&joined).is_ok_and(|meta| meta.file_type().is_symlink()) {
                return Err(Error::Invalid(format!(
                    "tool {} input {} must stay inside the plugin",
                    tool.name,
                    tool.input.display()
                )));
            }
            if let (Ok(root), Ok(target)) =
                (dunce::canonicalize(root), dunce::canonicalize(&joined))
                && !target.starts_with(&root)
            {
                return Err(Error::Invalid(format!(
                    "tool {} input {} must stay inside the plugin",
                    tool.name,
                    tool.input.display()
                )));
            }
        }
        Ok(())
    }

    fn check_options(&self) -> Result<(), Error> {
        for (key, setting) in self.settings.iter() {
            if let Setting::Select {
                options, default, ..
            } = setting
                && (options.is_empty()
                    || default
                        .as_ref()
                        .is_some_and(|default| !options.contains(default)))
            {
                return Err(Error::Invalid(format!(
                    "setting {key} needs options, and its default must be one of them"
                )));
            }
            if let Some(schema) = setting.schema() {
                if !schema.is_object() {
                    return Err(Error::Invalid(format!(
                        "setting {key} schema must be a JSON object"
                    )));
                }
                crate::schema::Validator::compile(schema).map_err(|error| {
                    Error::Invalid(format!("setting {key} schema does not compile: {error}"))
                })?;
                let default = setting.default_value();
                if !default.is_null()
                    && let Some(failure) = settings::schema_failure(key, setting, &default)
                {
                    return Err(Error::Invalid(failure));
                }
            }
            if matches!(setting, Setting::Secret { .. }) && key.len() > crate::secret::MAX_KEY {
                return Err(Error::Invalid(format!(
                    "secret setting {key} needs a key of at most {} bytes",
                    crate::secret::MAX_KEY
                )));
            }
        }
        Ok(())
    }

    fn check_events(&self) -> Result<(), Error> {
        for event in &self.events {
            let Some(kind) = event.strip_prefix("thread.") else {
                return Err(Error::Invalid(format!("unknown event {event:?}")));
            };
            if !kg_domain::EventKind::LIVE_TYPES.contains(&kind) {
                return Err(Error::Invalid(format!("unknown event {event:?}")));
            }
        }
        if !self.events.is_empty() && !self.powers.areas.contains(&Area::Threads) {
            return Err(Error::Invalid("thread events need the threads area".into()));
        }
        Ok(())
    }

    fn check_schedules(&self) -> Result<(), Error> {
        let mut ids = BTreeSet::new();
        for schedule in &self.schedules {
            if schedule.id.trim().is_empty() || !ids.insert(&schedule.id) {
                return Err(Error::Invalid("schedules need unique nonempty ids".into()));
            }
            if !(1..=MAX_EVERY).contains(&schedule.every) {
                return Err(Error::Invalid(format!(
                    "schedule {} runs every 1 to {MAX_EVERY} minutes",
                    schedule.id
                )));
            }
        }
        Ok(())
    }

    fn check_native(&self, data_dir: &Path) -> Result<(), Error> {
        for program in &self.powers.run {
            fetch::check_program(program, data_dir)?;
        }
        Ok(())
    }

    fn check_sidecar(&self, data_dir: &Path) -> Result<(), Error> {
        let entries = &self.powers.sidecar;
        if entries.len() > MAX_SIDECAR {
            return Err(Error::Invalid(format!(
                "at most {MAX_SIDECAR} sidecar entries"
            )));
        }
        let local_ports: BTreeSet<u16> = self
            .powers
            .fetch
            .iter()
            .filter_map(|fetch| match fetch.kind() {
                Ok(FetchKind::Loopback { port, .. }) => Some(port),
                _ => None,
            })
            .collect();
        let mut programs = BTreeSet::new();
        for entry in entries {
            if !programs.insert(entry.program.as_str()) {
                return Err(Error::Invalid(format!(
                    "sidecar {} is listed twice",
                    entry.program
                )));
            }
            if !(1..=MAX_SIDECAR_PORTS).contains(&entry.ports.len()) {
                return Err(Error::Invalid(format!(
                    "sidecar {} needs 1 to {MAX_SIDECAR_PORTS} ports",
                    entry.program
                )));
            }
            if let Some(port) = entry.ports.iter().find(|port| !local_ports.contains(port)) {
                return Err(Error::Invalid(format!(
                    "sidecar {} port {port} needs a matching loopback fetch entry",
                    entry.program
                )));
            }
            fetch::check_sidecar_program(entry, data_dir)?;
        }
        Ok(())
    }

    fn check_downloads(&self) -> Result<(), Error> {
        let mut seen = BTreeSet::new();
        for download in &self.powers.downloads {
            if let Some(fetch::LocalHost::IpLiteral) = fetch::local_host(&download.host) {
                return Err(Error::Invalid(format!(
                    "downloads host {:?} must be a hostname, not an IP literal",
                    download.host
                )));
            }
            if !matches!(parse_fetch_host(&download.host), Ok(FetchKind::Remote)) {
                return Err(Error::Invalid(format!(
                    "downloads host {:?} must be a remote hostname, like api.github.com",
                    download.host
                )));
            }
            if !(1..=crate::downloads::HARD_MAX_DOWNLOAD_BYTES).contains(&download.max_bytes) {
                return Err(Error::Invalid(format!(
                    "downloads from {} allows 1 to {} bytes, not {}",
                    download.host,
                    crate::downloads::HARD_MAX_DOWNLOAD_BYTES,
                    download.max_bytes
                )));
            }
            if !seen.insert(download.host.to_ascii_lowercase()) {
                return Err(Error::Invalid(format!(
                    "downloads lists {} twice",
                    download.host
                )));
            }
        }
        Ok(())
    }

    fn check_fetch(&self) -> Result<(), Error> {
        let mut local = 0;
        for fetch in &self.powers.fetch {
            if let Some(fetch::LocalHost::IpLiteral) = fetch::local_host(&fetch.host) {
                return Err(Error::Invalid(format!(
                    "fetch host {:?} must be a hostname, not an IP literal",
                    fetch.host
                )));
            }
            if matches!(fetch.kind()?, FetchKind::Loopback { .. }) {
                local += 1;
                if local > LOCAL_FETCH_CAP {
                    return Err(Error::Invalid(format!(
                        "at most {LOCAL_FETCH_CAP} local fetch entries"
                    )));
                }
            }
        }
        Ok(())
    }

    fn check_exports(&self) -> Result<(), Error> {
        let mut seen = BTreeSet::new();
        for name in &self.exports {
            if name.is_empty() || !seen.insert(name) {
                return Err(Error::Invalid(format!(
                    "exports must be unique, nonempty names: {name:?}"
                )));
            }
        }
        Ok(())
    }

    fn check_calls(&self) -> Result<(), Error> {
        if self.powers.calls.contains(&self.id) {
            return Err(Error::Invalid("a plugin cannot call itself".into()));
        }
        Ok(())
    }

    fn check_read(&self, data_dir: &Path) -> Result<(), Error> {
        for entry in &self.powers.read {
            read_root(entry, data_dir)?;
        }
        Ok(())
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

    fn check_skills(&self, root: &Path) -> Result<(), Error> {
        for skill in &self.skills {
            let path = inside(root, skill).ok_or_else(|| {
                Error::Invalid(format!(
                    "skill {} must stay inside the plugin",
                    skill.display()
                ))
            })?;
            let root = dunce::canonicalize(root)?;
            let path = dunce::canonicalize(path)?;
            if !path.starts_with(&root) || !path.join("SKILL.md").is_file() {
                return Err(Error::Invalid(format!(
                    "skill {} needs a SKILL.md inside the plugin",
                    skill.display()
                )));
            }
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| Error::Invalid("skill folder needs a UTF-8 name".into()))?;
            let text = std::fs::read_to_string(path.join("SKILL.md"))?;
            kg_domain::Skill::parse(
                name,
                &text,
                kg_domain::SkillSource::Plugin,
                Some(path.join("SKILL.md")),
            )
            .map_err(|error| Error::Invalid(error.to_string()))?;
        }
        Ok(())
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

fn tool_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

fn plain_line(text: &str) -> Result<(), Error> {
    if text.chars().any(kg_domain::unsafe_char) {
        Err(Error::Invalid(format!(
            "{text:?} is shown on the approval screen and must be one plain line"
        )))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests;

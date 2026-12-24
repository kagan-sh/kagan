use std::collections::BTreeMap;
use std::ops::Deref;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use crate::area::with_app;
use crate::authoring::contributions::{StatusContribution, forbidden_status_char};
use crate::module::{HostArguments, HostError, HostValue};
use crate::runtime::host::notify_changed;
use crate::runtime::ui_host::UiCx;
use kg_domain::PluginId;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusTone {
    #[default]
    Quiet,
    Busy,
    Needs,
    Failed,
}

impl StatusTone {
    #[must_use]
    pub(crate) fn parse(name: &str) -> Option<Self> {
        match name {
            "quiet" => Some(Self::Quiet),
            "busy" => Some(Self::Busy),
            "needs" => Some(Self::Needs),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusItem {
    pub id: PluginId,
    pub title: String,
    pub text: String,
    pub tone: StatusTone,
    pub tooltip: Option<String>,
    /// The plugin's command the item runs when the person clicks it.
    pub command: Option<String>,
    pub icon: Option<String>,
}

#[derive(Clone)]
pub struct PluginStrip {
    shared: Arc<Mutex<StripState>>,
}

pub struct StripState {
    items: BTreeMap<PluginId, StatusItem>,
}

impl std::fmt::Debug for PluginStrip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginStrip").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for StripState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StripState").finish_non_exhaustive()
    }
}

pub struct StripRead<'a> {
    guard: MutexGuard<'a, StripState>,
}

impl std::fmt::Debug for StripRead<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StripRead").finish_non_exhaustive()
    }
}

impl Deref for StripRead<'_> {
    type Target = StripState;

    fn deref(&self) -> &Self::Target {
        &self.guard
    }
}

fn registry() -> &'static Mutex<Option<PluginStrip>> {
    static CURRENT: OnceLock<Mutex<Option<PluginStrip>>> = OnceLock::new();
    CURRENT.get_or_init(|| Mutex::new(None))
}

impl PluginStrip {
    pub(crate) fn init() {
        let strip = Self {
            shared: Arc::new(Mutex::new(StripState {
                items: BTreeMap::new(),
            })),
        };
        *kg_process::lock(registry()) = Some(strip);
    }

    #[must_use]
    pub fn global<C: ?Sized>(_cx: &C) -> Option<Self> {
        kg_process::lock(registry()).clone()
    }

    pub fn read<C: ?Sized>(&self, _cx: &C) -> StripRead<'_> {
        StripRead {
            guard: kg_process::lock(&self.shared),
        }
    }

    pub fn update<C: ?Sized, R>(
        &self,
        _cx: &C,
        update: impl FnOnce(&mut StripState, &mut UiCx) -> R,
    ) -> R {
        let mut state = kg_process::lock(&self.shared);
        let mut cx = crate::runtime::ui_host::UiCx::new();
        update(&mut state, &mut cx)
    }

    pub(crate) fn clear_id(&self, id: &PluginId) {
        self.update(&(), |strip, _| strip.clear(id, None));
    }
}

impl StripState {
    pub fn items(&self) -> impl Iterator<Item = &StatusItem> {
        self.items.values()
    }

    pub(crate) fn set(&mut self, item: StatusItem, cx: Option<&mut UiCx>) {
        if self.items.get(&item.id) == Some(&item) {
            return;
        }
        self.items.insert(item.id.clone(), item);
        notify_changed();
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    pub(crate) fn clear(&mut self, id: &PluginId, cx: Option<&mut UiCx>) {
        if self.items.remove(id).is_some() {
            notify_changed();
            if let Some(cx) = cx {
                cx.notify();
            }
        }
    }
}

const STATUS_CAP: usize = 120;

pub(crate) fn set_status(
    plugin: &PluginId,
    status: Option<&StatusContribution>,
    secrets: &crate::secret::Store,
    arguments: &HostArguments,
) -> Result<HostValue, HostError> {
    let Some(status) = status else {
        return Err(HostError::new(format!(
            "plugin {plugin} has no status item; declare ui.status in kagan.json"
        )));
    };
    let text = match arguments.value(0)? {
        HostValue::Null => None,
        HostValue::Str(text) => Some(status_text(&secrets.redact(plugin, text))?),
        _ => {
            return Err(HostError::new(
                "setStatus needs one line of text, or null to hide it",
            ));
        }
    };
    let options = status_options(plugin, secrets, arguments.get(1))?;
    let item = text.map(|text| crate::StatusItem {
        id: plugin.clone(),
        title: status.title.clone(),
        text,
        tone: options.tone,
        tooltip: options.tooltip,
        command: status.command.clone(),
        icon: status.icon.clone(),
    });
    with_app(|_| {
        let strip = crate::PluginStrip::global(&())
            .ok_or_else(|| HostError::new("the activity strip is unavailable"))?;
        strip.update(&(), |strip, cx| match item {
            Some(item) => strip.set(item, Some(cx)),
            None => strip.clear(plugin, Some(cx)),
        });
        Ok(HostValue::Null)
    })?
}

fn status_text(text: &str) -> Result<String, HostError> {
    if text.trim().is_empty() {
        return Err(HostError::new(
            "setStatus needs text; use null to hide the item",
        ));
    }
    let count = text.chars().count();
    if count > STATUS_CAP {
        return Err(HostError::new(format!(
            "status text is {count} characters; the cap is {STATUS_CAP}"
        )));
    }
    if text.chars().any(forbidden_status_char) {
        return Err(HostError::new(format!(
            "status text must be one plain line of at most {STATUS_CAP} characters, with no control or bidi/format characters"
        )));
    }
    Ok(text.to_owned())
}

struct Options {
    tone: crate::StatusTone,
    tooltip: Option<String>,
}

fn status_options(
    plugin: &PluginId,
    secrets: &crate::secret::Store,
    options: Option<&HostValue>,
) -> Result<Options, HostError> {
    let mut parsed = Options {
        tone: crate::StatusTone::Quiet,
        tooltip: None,
    };
    let Some(options) = options.filter(|options| !options.is_null()) else {
        return Ok(parsed);
    };
    let HostValue::Object(fields) = options else {
        return Err(HostError::new(
            "setStatus options must be an object with only tone and tooltip",
        ));
    };
    for (key, value) in fields {
        match key.as_str() {
            "tone" => {
                let HostValue::Str(name) = value else {
                    return Err(tone_error());
                };
                parsed.tone = crate::StatusTone::parse(name).ok_or_else(tone_error)?;
            }
            "tooltip" => {
                let HostValue::Str(text) = value else {
                    return Err(HostError::new("tooltip must be a string"));
                };
                parsed.tooltip = Some(status_text(&secrets.redact(plugin, text))?);
            }
            _ => {
                return Err(HostError::new(
                    "setStatus options take only tone and tooltip",
                ));
            }
        }
    }
    Ok(parsed)
}

fn tone_error() -> HostError {
    HostError::new("tone must be one of quiet, busy, needs or failed")
}

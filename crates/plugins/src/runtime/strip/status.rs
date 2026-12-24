use kg_domain::PluginId;

use crate::authoring::contributions::{StatusContribution, forbidden_status_char};
use crate::module::{HostArguments, HostError, HostValue};
use crate::runtime::context::with_app;

const STATUS_CAP: usize = 120;

pub(crate) fn set_status(
    plugin: &PluginId,
    generation: u64,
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
    let item = text.map(|text| super::handle::StatusItem {
        id: plugin.clone(),
        title: status.title.clone(),
        text,
        tone: options.tone,
        tooltip: options.tooltip,
        command: status.command.clone(),
        icon: status.icon.clone(),
    });
    with_app(|host| {
        let state = host.read(&());
        let live = state.active.get(plugin).is_some_and(|active| {
            active.generation == generation
                && (active.loaded.is_some()
                    || active
                        .loading
                        .as_ref()
                        .is_some_and(|loading| loading.generation == generation))
        });
        if !live {
            return Ok(HostValue::Null);
        }
        let strip = super::handle::PluginStrip::global(&())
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
    tone: super::handle::StatusTone,
    tooltip: Option<String>,
}

fn status_options(
    plugin: &PluginId,
    secrets: &crate::secret::Store,
    options: Option<&HostValue>,
) -> Result<Options, HostError> {
    let mut parsed = Options {
        tone: super::handle::StatusTone::Quiet,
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
                parsed.tone = super::handle::StatusTone::parse(name).ok_or_else(tone_error)?;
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
